#!/bin/sh
# Installs, starts, upgrades and removes the packages in containers that run
# systemd. Needs Docker, and no rights on this machine.
# Usage: smoke-test.sh --build                 test versions, after build.sh
#        smoke-test.sh <el8|el9|fedora|ubuntu|debian>...
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$here/../.." && pwd)
out="$root/dist/linux"
port=18480

if [ "${1:-}" = --build ]; then
  # The key of `update-e2e`: 32 bytes of 42. It signs nothing real.
  BANC_RELEASE_KEY=$(printf '2a%.0s' $(seq 32))
  BANC_RELEASE_PUBLIC_KEY=197f6b23e16c8532c6abc838facd5ea789be0c76b2920334039bfa8b3d368d61
  export BANC_RELEASE_KEY BANC_RELEASE_PUBLIC_KEY
  export BANC_UPDATE_SITE="http://127.0.0.1:$port" BANC_UPDATE_CHECK_SECS=3
  for version in 1.0.0 1.1.0; do
    BANC_WITHOUT_COMMAND=1 "$here/build.sh" "$version" --test
  done
  for version in 1.2.0 1.3.0; do
    "$here/build.sh" "$version" --test
  done
  site="$out/test/site"
  rm -rf "$site"
  cd "$root"
  cargo xtask payload --programs "$out/test/programs-1.2.0" --out "$out/test/payload"
  cargo xtask sign-release --version 1.2.0 --payloads "$out/test/payload" --out "$out/test/update.json"
  mkdir -p "$site/latest/download" "$site/download"
  mv "$out/test/update.json" "$site/latest/download/"
  mv "$out/test/payload/assets" "$site/download/v1.2.0"
  exit 0
fi

fail() {
  echo "FAILED ($system): $1" >&2
  exit 1
}

# wait_for <seconds> <message> <command...>
wait_for() {
  left=$1
  message=$2
  shift 2
  until "$@" >/dev/null 2>&1; do
    left=$((left - 1))
    [ "$left" -gt 0 ] || fail "$message"
    sleep 1
  done
}

cleanup() {
  status=$?
  if [ "$status" != 0 ]; then
    docker exec "$box" sh -c 'journalctl -u banc-agent --no-pager | tail -n 40; tail -n 40 /var/log/banc/* /tmp/window.log' >&2 || true
  fi
  docker rm -f -v "$box" >/dev/null 2>&1 || true
}

# A machine with systemd. No --privileged: only what systemd asks for.
boot() {
  docker rm -f -v "$box" >/dev/null 2>&1 || true
  docker run -d --name "$box" --cap-add SYS_ADMIN --security-opt apparmor=unconfined \
    --security-opt seccomp=unconfined --cgroupns private --tmpfs /run --tmpfs /tmp \
    -v "$out:/packages:ro" -e container=docker "banc-linux-test:$system" \
    sh -c 'mount -o remount,rw /sys/fs/cgroup && exec /sbin/init' >/dev/null
  wait_for 60 "systemd does not start" box systemctl list-units
  box useradd -m lea
}

box() {
  docker exec "$box" "$@"
}
lea() {
  docker exec -u lea "$box" "$@"
}

# Installs a file, as a person does with the one they downloaded.
package() {
  case $format in
    rpm) box dnf -y --disablerepo='*' "$1" "/packages/$2" ;;
    deb) box env DEBIAN_FRONTEND=noninteractive apt-get -qq -y --allow-downgrades \
      --no-install-recommends $1 "/packages/$2" ;;
  esac
}
install() {
  package install "$1"
}
file() {
  case $format in
    rpm) echo "$2/banc-$1-1.x86_64.rpm" ;;
    deb) echo "$2/banc_$1_amd64.deb" ;;
  esac
}
running() {
  lea /opt/banc/bin/banc-agent status | grep -q "^  \"version\": \"$1\""
}
untouched() {
  case $format in
    rpm) box rpm -V banc ;;
    deb) [ -z "$(box dpkg -V banc)" ] ;;
  esac || fail "a file of the package was changed"
}
# The command of a person, in a new terminal and without its path.
command_is() {
  [ "$(box su - lea -c 'banc --version')" = "banc $1" ] && [ "$(lea banc --version)" = "banc $1" ]
}
# Not even a link that leads nowhere.
no_command() {
  box test ! -e /usr/local/bin/banc && box test ! -L /usr/local/bin/banc
}
no_program() {
  ! box sh -c 'ls -l /proc/[0-9]*/exe 2>/dev/null' | grep -q /opt/banc
}

upgrades() {
  boot
  install "$(file 1.0.0 test)"
  wait_for 30 "1.0.0 does not answer" running 1.0.0
  box systemctl is-enabled --quiet banc-agent || fail "the service does not start with the machine"
  [ "$(box systemctl show -p FragmentPath banc-agent | sed 's|=/lib|=/usr/lib|')" = \
    FragmentPath=/usr/lib/systemd/system/banc-agent.service ] || fail "another unit hides the one of the package"
  box test ! -e /etc/systemd/system/banc-agent.service || fail "the service is registered twice"
  # What the window does when the service stays silent.
  box /opt/banc/bin/banc-agent service install
  box test ! -e /etc/systemd/system/banc-agent.service || fail "the service is registered twice"
  box sh -c 'echo secret >/var/lib/banc/secrets-of-this-machine'

  # The helper of a person who is there.
  docker exec -d -u lea "$box" dbus-run-session /opt/banc/bin/banc-session
  wait_for 10 "the helper does not start" box pgrep -x banc-session

  install "$(file 1.1.0 test)"
  wait_for 30 "the package does not upgrade" running 1.1.0

  # An automatic update over the package, once a person agrees.
  docker exec -d -w /packages/test/site "$box" python3 -m http.server --bind 127.0.0.1 "$port"
  wait_for 60 "1.2.0 is not announced" sh -c \
    "docker exec $box /opt/banc/bin/banc-agent status | tr -d ' \n' | grep -q '\"phase\":\"available\",\"version\":\"1.2.0\"'"
  running 1.1.0 || fail "installed without anyone agreeing"
  no_command || fail "these versions had no command"
  lea /opt/banc/bin/banc-agent update >/dev/null
  wait_for 90 "1.2.0 is not installed" running 1.2.0
  wait_for 60 "the update does not finish" box test ! -e /opt/banc/bin.update/pending.json
  untouched
  # The update brings the command, though the agent that applied it had none.
  command_is 1.2.0 || fail "no banc command after the update"
  lea banc status | grep -q '^Banc *1\.2\.0' || fail "banc status: $(lea banc status 2>&1)"
  said=$(lea banc doctor) && fail "banc doctor finds nothing wrong without a team"
  echo "$said" | grep -q '^ok    Command' || fail "banc doctor: $said"
  echo "$said" | grep -q '^ok    Service' || fail "banc doctor: $said"
  echo "$said" | grep -q '^FAIL  Team' || fail "banc doctor: $said"
  lea banc logs --lines 200 | grep -q 'agent started' || fail "banc logs shows nothing"
  lea banc report --output /tmp/report.txt >/dev/null || fail "banc report"
  box grep -q '^==== logs' /tmp/report.txt || fail "the report is not complete"
  lea banc update >/dev/null || fail "banc update, with nothing to install"

  # Older packages do not come back over it.
  older=$(file 1.1.0 test)
  case $format in
    rpm) said=$(package reinstall "$older" 2>&1) ;;
    deb) said=$(package "install --reinstall" "$older" 2>&1) ;;
  esac
  echo "$said" | grep -q 'is kept' || fail "nothing said: $said"
  case $format in
    rpm) package downgrade "$(file 1.0.0 test)" ;;
    deb) install "$(file 1.0.0 test)" ;;
  esac
  sleep 5
  running 1.2.0 || fail "an old package replaced a newer version"

  # A package that arrives while someone works in Resolve.
  box sh -c 'mkdir -p /opt/resolve/bin && cp "$(command -v sleep)" /opt/resolve/bin/resolve'
  docker exec -d -u lea "$box" /opt/resolve/bin/resolve 600
  wait_for 5 "no Resolve" box pgrep -x resolve
  install "$(file 1.3.0 test)"
  sleep 8
  running 1.2.0 || fail "replaced while Resolve is open"
  box pkill -x resolve
  wait_for 60 "1.3.0 is not installed once Resolve is closed" running 1.3.0
  wait_for 60 "the update does not finish" box test ! -e /opt/banc/bin.update/pending.json
  command_is 1.3.0 || fail "the banc command is not of the new version"
  untouched

  # An administrator who turned the service off is obeyed.
  box systemctl disable --now -q banc-agent
  case $format in
    rpm) package reinstall "$(file 1.3.0 test)" ;;
    deb) package "install --reinstall" "$(file 1.3.0 test)" ;;
  esac
  box systemctl is-active -q banc-agent && fail "the package started a service that was turned off"
  box systemctl enable --now -q banc-agent
  wait_for 30 "the service does not come back" running 1.3.0

  remove
  box grep -q secret /var/lib/banc/secrets-of-this-machine || fail "the state is gone"
  install "$(file 1.0.0 test)"
  wait_for 30 "installed again, the service does not start" running 1.0.0
  # Someone's own program of this name.
  box sh -c 'printf "#!/bin/sh\necho mine\n" >/usr/local/bin/banc && chmod 755 /usr/local/bin/banc'
  install "$(file 1.3.0 test)"
  wait_for 30 "the package does not upgrade" running 1.3.0
  [ "$(lea banc)" = mine ] || fail "someone's banc was replaced"
  box sh -c 'grep -q "another program is at its place" /var/log/banc/banc-agent.*' ||
    fail "nothing says that banc is not available"
  remove "the one of someone"
  [ "$(lea banc)" = mine ] || fail "someone's banc was removed"
  box rm /usr/local/bin/banc
  if [ "$format" = deb ]; then
    box dpkg --purge banc
    box grep -q secret /var/lib/banc/secrets-of-this-machine || fail "the purge deletes the state"
  fi
}

remove() {
  case $format in
    rpm) box dnf -y --disablerepo='*' remove banc --noautoremove ;;
    deb) box apt-get -qq -y remove banc ;;
  esac
  no_program || fail "a program still runs: $(box ps ax)"
  box test ! -e /opt/banc || fail "something is left: $(box find /opt/banc)"
  box test ! -e /etc/xdg/autostart/com.banc.session.desktop || fail "the helper still starts at login"
  box systemctl cat banc-agent >/dev/null 2>&1 && fail "the service is still known"
  [ -n "${1:-}" ] || no_command || fail "the banc command is still there"
  return 0
}

# The packages of the release themselves, with their window.
release() {
  boot
  package install "${1#"$out/"}"
  wait_for 30 "the service does not answer" lea /opt/banc/bin/banc-agent status
  [ "$(lea xdg-mime query default x-scheme-handler/banc)" = com.banc.app.desktop ] ||
    fail "banc:// links open nothing"
  wait_for 10 "no banc command" lea banc --version
  lea banc status || fail "banc status"
  box desktop-file-validate /usr/share/applications/com.banc.app.desktop
  docker exec -d -u lea "$box" sh -c 'dbus-run-session xvfb-run -a /opt/banc/bin/banc-app \
    "banc://join?u=https%3A%2F%2Fbanc.test&k=k&a=a" >/tmp/window.log 2>&1'
  wait_for 60 "the window does not open" box pgrep -f WebKitWebProcess
  # Its page asks the agent: it is not only a frame.
  wait_for 30 "the window shows nothing" lea sh -c 'grep -rq "window opened" ~/.local/state/banc/logs'
  sleep 5
  box pgrep -f banc-app-webkit >/dev/null || fail "the window closed by itself"
  wait_for 10 "the window does not start the helper" box pgrep -x banc-session
  remove
}

for system in "$@"; do
  box="banc-linux-smoke-$system"
  case $system in
    el* | fedora) format=rpm ;;
    *) format=deb ;;
  esac
  docker build -q --target "test-$system" -t "banc-linux-test:$system" "$here" >/dev/null
  trap cleanup EXIT
  upgrades
  for found in "$out"/*."$format"; do
    release "$found"
  done
  cleanup
  trap - EXIT
  echo "$system: all checks passed"
done

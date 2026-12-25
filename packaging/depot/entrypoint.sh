#!/bin/sh
# Starts the depot's agent, and joins the team the first time.
#
# BANC_INVITE  the invitation link (banc://join?..., or the https:// one of a
#              workstation), read only while the depot belongs to no team
# BANC_NAME    optional, the name shown in the web admin
#
# The agent runs without --service: it never looks for a new version of
# itself. A new image is the only way to change it.
set -eu
umask 077

state=/var/lib/banc
invite=${BANC_INVITE:-}
name=${BANC_NAME:-depot}
# The agent does not need them, and its environment can be read.
unset BANC_INVITE BANC_NAME

say() {
  echo "banc-depot: $1" >&2
}

if [ ! -w "$state" ]; then
  say "$state cannot be written by user $(id -u):$(id -g). Give it the folder, or set \`user:\` to the folder's owner."
  exit 1
fi

# A volume that nobody named is called by 64 hexadecimal digits. Docker makes
# one when nothing is mounted on this folder, and some systems, TrueNAS among
# them, start the next container on an empty one: the depot would lose its
# identity and its files at the first update.
unnamed_volume() {
  grep -Eq "/volumes/[0-9a-f]{64}/_data $state " /proc/self/mountinfo
}

# Runs next to the agent, which does the enrollment. The link is single-use:
# a refusal is final, only a server that cannot be reached is asked again.
join() {
  pause=1
  while :; do
    sleep "$pause"
    if answer=$(banc-agent enroll "$invite" --name "$name" 2>&1); then
      case "$answer" in
        *'"machine_role": "depot"'*)
          say "joined the team. BANC_INVITE has been used and can be removed."
          ;;
        *)
          say "joined, but NOT as a depot: this invitation was for another type of machine."
          say "Remove this machine in the web admin, delete the volume, and use a depot invitation."
          ;;
      esac
      return
    fi
    case "$answer" in
      *'"code": "server_unreachable"'* | *'"code": "bad_answer"'*)
        say "the server does not answer yet, trying again"
        pause=30
        ;;
      *'"code": '*)
        say "invitation refused: $(echo "$answer" | sed -n 's/^ *"message": //p')"
        return
        ;;
      # The agent is still starting.
      *) pause=1 ;;
    esac
  done
}

# The agent asks for a new invitation when either file is missing.
if [ -e "$state/agent.json" ] && [ -e "$state/secrets/machine-key" ]; then
  [ -z "$invite" ] || say "already in a team: BANC_INVITE is ignored and can be removed."
  if unnamed_volume; then
    say "WARNING: $state is in a volume without a name, which the next update may leave behind."
    say "Before any update, copy it to a storage of the NAS and mount that storage on $state."
  fi
elif [ -n "$invite" ] && unnamed_volume; then
  say "NOT joining: no storage is mounted on $state, so an update would lose the depot."
  say "Mount a storage of the NAS on $state, exactly this path. The invitation has not been used."
elif [ -n "$invite" ]; then
  join &
else
  say "not in a team yet: set BANC_INVITE, or run \`banc-agent enroll '<link>'\` in this container."
fi

exec banc-agent --state-dir "$state" --log-dir "$state/logs" --stderr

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
elif [ -n "$invite" ]; then
  join &
else
  say "not in a team yet: set BANC_INVITE, or run \`banc-agent enroll '<link>'\` in this container."
fi

exec banc-agent --state-dir "$state" --log-dir "$state/logs" --stderr

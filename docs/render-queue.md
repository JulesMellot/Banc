# The render queue

Someone asks for a render, and a machine of the team makes it: a render machine, an idle workstation, or their own workstation later. This page describes the queue (lot 6.2). **Nothing runs a job yet**: the session helper will (lot 6.3), and until then neither the window nor the web admin shows any of this.

Types and limits are in `banc_proto::render`, the queue in `banc_server::renders`, its rules in `banc_server::renders::rules`, the permission in `banc_agent::renders`.

## A job is data

| Field | Checked by the server |
|---|---|
| Project, and number of its published version | Both exist. The version never changes, so what is rendered is what was asked |
| Timeline, preset | Names of Resolve: 1 to 512 bytes, not blank, no control character. They are only compared with the names Resolve lists. Resolve allows a `/` in them, so **nobody may make a path of them** |
| `not_before`, optional | 30 days ahead at most. In the past, it is now |
| `own_only` | The render stays on the workstation that asks |
| Who asks, chosen machine, state, dates | Set by the server, never by the request |

There is no command, no script, no path and no output folder. The renderer receives the BLAKE3 hash of the version with the job.

100 jobs at most wait or run for the team, 20 for each machine that asks. The last 200 that are over stay listed. The same order sent again, while the first is not over, answers with the first.

## States

| From | Taken | Given back, or machine lost | Finished | Failed | Cancelled |
|---|---|---|---|---|---|
| `waiting` | `running` | | | `failed` | `cancelled` |
| `running` | | `waiting` | `done` | `failed` | `cancelled` |
| `done`, `failed`, `cancelled` | | | | | |

An empty cell is refused. Only the machine that asked, or the machine of an admin, cancels. The renderer learns it the next time it speaks.

## Which machine

`rules::choose` is a pure function. It takes the first free machine in this order: one enrolled as a render machine, an idle volunteer, the workstation that asked. At equal rank, the lowest number wins. With several jobs, each chosen machine counts as busy for the next one.

A machine can take a job when nothing in this list stops it. `machines` answers with the first obstacle of each machine:

| Obstacle | Meaning |
|---|---|
| `offline` | Not connected |
| `no_resolve`, `resolve_version` | Resolve is missing, or is not the version of the manifest. If the manifest requires none, the version of the asker counts |
| `manifest_behind` | It has not applied the latest manifest, or refused it |
| `packages` | A required package is not installed. One with no build for this system counts too: the render would lack it |
| `silent` | Connected, but it did not offer itself in the last 2 minutes |
| `not_allowed` | Its owner did not allow renders for the others |
| `rendering`, `in_use` | Busy |

## Consent

**A machine renders for others only if a person allowed it on that machine.** The permission is in `renders.json`, in the agent's private folder for this identity: a machine that joins another team starts without it. `render_consent` on the [local endpoint](workstation.md#local-endpoint) reads or changes it, and nothing the server sends can.

The agent carries the requests of the session helper, and checks three times:

1. An offer leaves with `for_others` off if the permission is off, whatever the helper said.
2. A job that comes back is given back unless the permission is on, or the job is this machine's own. The server is not believed on this: the agent remembers the orders it sent (40 at most) and compares the number, the order and the hash of the version.
3. If the permission is withdrawn during a render, the next word of the helper gives the job back, and the helper is told to stop.

**The role of render machine is not a permission.** The admin chooses it in the invitation, it is fixed at enrollment, and it only puts the machine first. The answer to the enrollment comes from the server, so if the role were enough, a compromised server could turn a workstation into a render machine. The price is one click on each render machine.

## Taking a job

The server never sends a job. It sends `renders_waiting` on the control channel, without any content, and the machine comes and asks:

1. `next`, with the offer of this moment (`idle`, `for_others`). The answer is a job, or `nothing`.
2. For 10 seconds after a notice, a job only goes to a render machine, so that a better one has the time to show up. The machine chosen meanwhile gets `nothing` with `again_secs`: it asks once more after that time. Without `again_secs`, it waits for the next notice.
3. The job comes with a lease: its number and the attempt. `report` says every minute that the machine still works, then `done`, `failed` with a reason, or `given_back`. `lease_lost` means: stop, and publish nothing for this job.

The notice goes out when a job is asked, when its time comes, when it returns to the queue, and every 5 minutes as long as one waits. A machine also asks once when it connects, since it may have missed one. Nothing is sent when nothing waits, and a workstation never asks in a loop.

Each request is one transaction under the lock of the database, so two machines cannot take the same job.

## When something goes wrong

| What happens | What the server does |
|---|---|
| No word from the renderer for 5 minutes | The job goes back to the queue. The second time, it fails (`machine_lost`) |
| The renderer speaks after that | `lease_lost`, nothing changes, even if the same machine took the job again |
| The renderer gives the job back | Back to the queue. The fifth time, it fails (`given_back_too_often`) |
| The server restarts | Jobs are in the database. Those in progress get a whole new lease, and everyone offers itself again |
| The clock of the server is changed | Leases and offers follow a clock that nobody sets. Only `not_before` follows the date |
| The renderer is revoked | As if it had disappeared, at once |
| The asker is revoked | A waiting job fails (`asker_revoked`). One in progress goes to its end |
| The version no longer exists | A waiting job fails (`version_missing`). One in progress goes to its end |
| The project no longer exists | Its jobs go with it, and the renderer gets `lease_lost` |
| An answer is lost | Asking, cancelling, `done` and `failed` can be sent again. A job whose answer was lost comes back after 5 minutes |

Projects cannot be archived yet. Lot 8.2 has to decide what becomes of their jobs.

The server looks at the times every 30 seconds, one query on a table of 300 rows at most. A deferred render can therefore start 30 seconds late.

An older server closes the stream without an answer, and the caller gets `server_unreachable`. An older agent skips the notice and shows as `silent`.

## What lot 6.3 has to do

- Send `render` and `render_consent` to the agent, never to the server directly.
- Have the agent repeat `renders_waiting` to the session helper. The agent skips this notice today.
- Offer the machine after a notice and at connection, with `idle` false while someone uses Resolve.
- Check the names against what Resolve lists, fetch the version by its hash, then the originals, and report what is missing with a `Failure`.
- Say `running` every minute (`RENEW_EVERY`), and stop on any refusal.
- Show the switch, the queue and the obstacles. Progress and the name of the exported file are not stored yet.

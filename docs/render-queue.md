# The render queue

Someone asks for a render, and a machine of the team makes it: a render machine, an idle workstation, or their own workstation later. The server keeps the queue and chooses the machine (lot 6.2), the session helper of that machine does the work (lot 6.3).

Types and limits are in `banc_proto::render`, the queue in `banc_server::renders`, its rules in `banc_server::renders::rules`, the permission in `banc_agent::renders`, the work in `banc_session::jobs`, the request in `banc_session::ask`.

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
| `switchover` | The team [changes its version of Resolve](server.md#changing-the-version-of-resolve). It comes right after `offline`, and no machine gets a job |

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
3. The job comes with a lease: its number and the attempt. `report` says every minute that the machine still works, then `done`, `failed` with a reason and up to 3 names of what is missing, or `given_back`. `lease_lost` means: stop, and publish nothing for this job.

The notice goes out when a job is asked, when its time comes, when it returns to the queue, when someone asks which machine can take it, and every 5 minutes as long as one waits. A machine also asks once when it connects, since it may have missed one. Nothing is sent when nothing waits, and a workstation never asks in a loop.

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

**An archived project.** A project is not [archived](projects.md#archiving-a-project) while one of its renders is running: the export would have nowhere to go. The waiting ones are cancelled with the archive, with the reason `project_archived`. The admin sees how many before they agree, and the person who asked sees the reason in the window. Nothing can be asked for an archived project. Reopening it does not bring the cancelled renders back.

The server looks at the times every 30 seconds, one query on a table of 300 rows at most. A deferred render can therefore start 30 seconds late.

An older server closes the stream without an answer, and the caller gets `server_unreachable`. An older agent skips the notice and shows as `silent`.

## Doing a job

`banc_session::jobs`, in the session helper of the machine that renders. The queue only says what to render: every step below is decided there.

1. **What must be right first**: the version of Resolve, the required packages and the declared library, with the same check as **Ouvrir dans Resolve**. A missing package ends the job with its name.
2. Synchronizes the project as usual, so that music, graphics and proxies are there.
3. Fetches the `.drp` by its hash and compares it once more.
4. Starts Resolve normally (never `-nogui`), selects the team's library, and imports the version as a new project, `Banc render <job>-<attempt>-<16 random digits>`. It is linked to nothing.
5. Compares the timeline and the preset with the names that Resolve lists. A timeline that uses clips [still on their proxies](ingest.md#clips-on-their-proxies) ends the job (`on_proxies`) with their names: the render would look finished and be of the quality of a proxy. The same is refused when it is asked for. Fetches the originals that are missing. Anything that cannot come ends the job with its name, before any render.
6. Hides [the drawings of a review](projects.md#comments-of-an-export-in-the-timeline), then renders the whole timeline into one file, in a folder of its own on the local disk, outside the Banc volume. The file is named `<project> v<version> (<job>)`.
7. Waits until exactly one file, not empty, no longer changes. Asks the server whether the job is still its own, then publishes with `banc-agent project export`, like [a render made in Resolve](projects.md#renders-made-in-resolve).
8. Closes and deletes the temporary project, deletes the local file, and closes Resolve if Banc started it.

While it renders, Resolve [does not say which library is open](resolve-bridge.md#while-resolve-renders). The render is followed and stopped by the identifier of the temporary project, known since its import. A job cancelled meanwhile is stopped, and its project is closed and deleted only once Resolve says that the render is over.

Resolve cannot list the plugins that a project uses. "Missing plugin" therefore means a required package of the manifest that is not installed. A plugin that nobody put in the manifest is not noticed, and Resolve may render without it.

### Nobody there

A machine offers itself as `idle` when both are true:

- **Resolve is surely closed.** Banc never uses a Resolve that a person left open: it may hold unsaved work. The interface says to close it before leaving.
- **Nobody is there** (`banc_platform::machine::is_unattended`): no key and no mouse for 5 minutes.

| System | What is known | Unknown, so not idle |
|---|---|---|
| macOS | Time since the last input, for the session on screen | Another user is on screen |
| Windows | Time since the last input, for the session on screen | Another user is on screen, or a remote session is cut |
| Linux | `loginctl`: the session is locked, or its desktop says it is idle and since when | No systemd, or a desktop that says neither |

The clock of the last input keeps running on a locked screen, so locking changes nothing on macOS and Windows.

### Someone comes back

| When | What happens |
|---|---|
| Before the render starts | The job goes back to the queue. The temporary project is deleted, Resolve stays open if it was started |
| During the render, they only touch the mouse or the keyboard | The render goes on. They see it in Resolve |
| During the render, they stop it, open another project or close Resolve | The job goes back. What they opened is never closed or changed |
| At the end | Only the temporary project is closed and deleted. Resolve stays open |

After giving a job back, the machine rests for 15 minutes, for the queue would give it the same one again, and the fifth time it fails.

Closing the temporary project loses what someone changed in it. Its name says what it is, and the project of the team is untouched.

### When something is cut

`render-job.json`, in the user's Banc folder, is written before each action. The next start of the helper reads it.

| Cut | What is left | What happens |
|---|---|---|
| Helper, before Resolve starts | Nothing, or the `.drp` | Given back at the next start, file deleted |
| Helper, after the import | The temporary project, perhaps open | Given back. The project is deleted by its name and its identifier. If it is open, only if nobody is there |
| Helper, during the render | The same, and a file on the local disk | The same. The file is deleted, never published |
| Helper, between the publication and `done` | A published file | `done` at the next start, if the state had the time to be written. Otherwise the job may be rendered twice: the second file has another name |
| Agent | Nothing | The lease is no longer renewed. After 5 minutes without an answer the helper stops, publishes nothing and cleans up. A shorter restart is not noticed |
| Resolve | The temporary project, in the library | Given back. The project is deleted the next time Resolve is open |
| Machine | All of the above | The queue takes the job back after 5 minutes. The rest is cleaned at the next session |
| Server or network | Nothing | As for the agent |
| Lease lost, job cancelled, permission withdrawn | Nothing | Stops at the next step or the next look, publishes nothing, cleans up |

Leftovers are looked for every 5 minutes, only while the state names some, and 50 at most. Banc deletes a project only if it is in that state. One of another machine in the same library, or one that Resolve imported under another name, stays: nothing proves that it is ours.

### What ignores the temporary project

A project whose name starts with `Banc render ` is not told as present, gets no version, and is followed neither by consolidation nor by the watcher of renders. It is linked to no project of the team, so the synchronization does not know it. Only the pause of the uploads applies: Resolve renders.

## Asking for a render

**Demander un rendu**, under each project of the window, for the project open in Resolve. `banc-session ask-render "Film"` lists its timelines and presets, and the same command with `--timeline` and `--preset` asks. In this order:

1. the preset exists here, and exactly one timeline has this name;
2. the files of the timeline can reach the other machines. One that is not published yet, retired, or outside the project is named, and nothing is asked. With **Seulement sur ce poste**, a file that is here is enough;
3. a version is published now, and the order carries its number.

**Rendus** lists the queue, cancels, and says what stops each machine. That question also sends a notice when the last one is more than 2 minutes old. The machines then say again whether they are free, so the window asks a second time 5 seconds later. The switch that allows renders for the others is there too, also on a render machine, with a reminder as long as it is off.

What the interface says, because Banc cannot change it: a session must be open, the machine awake, Resolve closed. The presets belong to each workstation, and the machine that renders needs one with the same name.

The person who asked gets a [notification](notifications.md) when the render is done or failed.

The progress of a render and the name of the exported file are not stored. The web admin does not show the queue.

# The workstation

The agent, window and session helper work together on the workstation. See [the server](server.md), [peer file commands](peer-files.md) and [team diagnostics](diagnostics.md).

## Language

Banc follows the system language, and uses English for one that it does not have. Choose **Language** in **This workstation** to change the window, tray menu and future notifications immediately. The window saves the choice in the owner-only file `language` in the user's state directory and wakes the session helper. The catalogues ship with Banc. No download or server setting is needed.

## Three programs

| Program | Runs as | Lifetime | Role in phase 1 |
|---|---|---|---|
| `banc-agent` | system service (root, LocalSystem) | always | Machine key, enrollment, connection to the server, inventory |
| `banc-app` (the window) | the user | while the window is open | `banc://` links, joining a team, the workstation's state, the admin key |
| `banc-session` | the user | the whole session | Tray icon with the agent's state, automatic synchronization while Resolve is open |

`banc`, typed [in a terminal](#the-banc-command), is a front to these programs.

The window and the tray icon never talk to the server about the workstation: they ask the agent, over its local endpoint. The one exception is the admin key, which belongs to a person, not to the machine: the window registers it on the server itself.

## Local endpoint

A Unix socket (`/run/banc/agent.sock` on Linux, `/var/run/banc/agent.sock` on macOS) or the named pipe `\\.\pipe\banc-agent` on Windows. Any local user may connect; the pipe's ACL lets authenticated users read and write.

One request per connection, framed like the control channel (`banc_proto::control::write_frame`). The requests are in `banc_proto::local`:

- `diagnostics` forwards a bounded batch of typed events from the window, session helper or updater.
- `publish` and `fetch` start verified byte streams for the requested hash. Local paths stay with the caller.
- `status`: version, enrollment (server, machine, roles, admin key fingerprint, connection state), inventory, packages, automatic update, tunnel to the shared library;
- `check_update`: looks for a new version now;
- `install_update`: installs the latest version, because a person agreed. Only a version signed with the release key is installed. `banc-agent update` sends it from a terminal;
- `next_change`: waits for another machine to change a project, 5 minutes at most, and answers with the numbers of the projects, which `project` lists anyway. The caller gives the position of its last answer, so nothing is lost in between. Eight callers wait at the same time at most; the next ones get `busy`;
- `library_password`: asks the server for the password of the shared library, for the window. The agent keeps nothing;
- `next_render`: waits until this machine should offer itself for a render, 5 minutes at most, with the same rules as `next_change`. The answer says nothing about the render;
- `render`: passes a request of [the render queue](render-queue.md) to the server, and checks on the way that this machine may do the job;
- `render_consent`: reads or changes the permission to render for others. Any local user may change it, like the other settings of the machine. The server cannot;
- `confirm_manual`: a person followed the instructions of a manual package ([with detection rules](#packages-installed-without-banc), Banc looks for it);
- `install_resolve`: a person agreed to install [the Resolve of the manifest](#the-installer-of-resolve), or asks to try again after a failure. The request names no version and no file;
- `resolve_installer`: after a failure, checks the installer again and answers with its path, for the window to open it. The caller chooses nothing;
- `enroll`: a link of an invitation, `banc://` or `https://`, or a server address and the key to copy, and an optional machine name. Refused while the machine belongs to a team. A machine the server has revoked can join again with a new invitation: it gets a new machine key, and the revoked one stays revoked.

Nothing on this endpoint runs a command chosen by the caller.

## Joining a team

```
user clicks the link: a page helps to install Banc, then opens banc://join?u=…&k=…&a=…
    │                  (or the window takes the invitation that the page copied)
    ▼
window (deep link) ── reads the link, shows the server and the admin key fingerprint
    │  one button: installs the service if it is missing, then joins
    ▼
agent (local endpoint)
    │ generates the machine key
    │ POST /api/v1/enroll, signed with it
    │ checks the answer's admin key against the link's fingerprint
    │ stores the key (secret store), then agent.json
    ▼
iroh connection to the server: hello, heartbeat every 5 minutes
```

If the server's admin key does not match the fingerprint, the agent refuses and keeps nothing: the link pointed to the wrong server, or the server is not trustworthy. The window says so (`error.admin_key_mismatch`).

The page is described in [the server](server.md#the-page-of-an-invitation).

**One button** (`joinTeam`, `ui/src/lib/join.ts`). It starts from what is there: it installs the service if it is missing, waits for it, then joins. After a failure the same button goes on from there, with the same invitation. An invitation that can never serve (used, expired, revoked) gives way to another one.

**The invitation is kept** (`ui/src-tauri/src/invitation.rs`) from the moment it arrives until it has served, so that a first start or a restart does not lose it: in the memory of the window and, under `invitation`, where the admin key is. If the keychain refuses, it lasts as long as the window. A link opened on a machine that is already in a team changes nothing, and the window says so.

**The first launch** (`ui/src/app/Welcome.svelte`) stages these same steps for a workstation that was never in a team (`showsWelcome`, `ui/src/lib/stage.ts`). It shares the invitation and the joining with the plain screen (`joining.svelte.ts`), and adds two things: an opening that one click skips, and a trial card that copies nothing, to learn which sentence allows formatting. Under it, the real window is already at work. A machine that was taken out of its team, or whose window has already been in one (`banc.welcomed` in its local storage), gets the plain screen, `Join.svelte`.

**Seeing it again** (`ui/src/app/Replay.svelte`). **Ce poste** has a line for whoever has the role of admin. It plays the same screen with a `Commands` of its own (`rehearsal`, `ui/src/lib/replay.ts`), built on invented answers: it has no way to the service, the clipboard or the server, and refuses any other command. It says that it is a demonstration. **Passer** and Escape leave it at any moment, back to the same place. The window goes on under it, and nothing on a card counts as seen meanwhile. A click in the web admin that calls the window, or an invitation, ends it.

**The copied invitation.** Without a link, the main button reads the clipboard, on that click and never otherwise: a recent macOS may ask the person whether Banc can paste. Only what `Invite::parse_link` accepts is kept. Any web page can write in the clipboard, so the team is shown and a second click joins it. Once it has joined, the window empties the clipboard if nothing was copied since. An invitation that came by the link leaves the clipboard as it is, because looking at it could ask the person again.

**After joining**, "Ce poste" starts with **Il reste à faire** (`ui/src/lib/todo.ts`): only what a person must do, among the disk of the projects, Resolve, the software to install by hand, the settings of Resolve and the shared library. With a single disk, the window has the volume prepared at once, without waiting for the first project, so that Resolve can be set up right away.

If the service is not registered, the window offers to install it, also without an invitation for a machine that was already in its team. A registered service that does not answer is only restarting, most often for an update: the window says so and waits, and offers a restart (administrator password) after 45 seconds, or 5 minutes during an update. The OS asks for the administrator password once (`banc_platform::elevate`), then runs `banc-agent service install`, which registers and starts the service: systemd unit `banc-agent.service`, launchd daemon `com.banc.agent`, Windows service `BancAgent`.

The launchd daemon has the type `Standard`, never `Background`, which made the transfers of a Mac five times slower ([measurements](measurements.md)). An agent registered before that corrects its file at its start, but launchd keeps the list that it read when the job was loaded. The next installation of an update loads it again, and so does a start of the Mac. For the others, [the service loads itself again](#a-list-that-launchd-keeps).

## What the agent keeps

| What | macOS | Windows | Linux |
|---|---|---|---|
| Enrollment (`agent.json`, no secret) | `/Library/Application Support/Banc` | `%ProgramData%\Banc` | `/var/lib/banc` |
| Machine key (`machine-key`) | `/Library/Application Support/Banc/secrets`, root, 0600 | Credential Manager (LocalSystem) | `/var/lib/banc/secrets`, root, 0600 |
| Permission to render for others, orders sent (`identities/<key>/renders.json`) | same folder as `agent.json` | same | same |
| Installer of Resolve, until its version is there (`resolve/`), and the last attempt if it failed (`resolve-installer.json`) | `/Library/Application Support/Banc` | `%ProgramData%\Banc` | `/var/lib/banc` |
| Logs | `/Library/Logs/Banc` | `%ProgramData%\Banc\logs` | `/var/log/banc` |

On Linux the service also creates `/var/lib/banc-resolve`, open to every user, for [Resolve's cache and stills](projects.md#settings). On macOS and Windows the user's own programs create that folder, in the one the system shares between users.

A missing key next to an `agent.json` makes the agent forget the enrollment: the machine enrolls again with a new key.

## Connection to the server

The agent dials the server's iroh identifier with the relay and direct addresses it received at enrollment. After the hello it sends a heartbeat at the interval the server asks (5 minutes), or a report when the inventory changed (Resolve installed or updated). A cut connection is retried after 1 s, then 2, 4… up to 5 minutes. The connection starts through the relay and becomes [direct](#direct-or-relayed) when it can. When the server answers that the machine is unknown or revoked, the agent stops trying and its state says `revoked`.

**The role of the person** comes with the welcome and again when an admin changes it. The agent keeps it in `agent.json` for the next start. It comes unsigned, so it only says what is shown and asked: it never deletes a file nor frees one. For a camera assistant, the version of Resolve of the team counts for nothing: no installer, no version to report, and `banc doctor` says nothing of Resolve, of the library or of Python. See [the server](server.md#the-role-of-a-person).

## Direct or relayed

The relay of the server is only there for when a direct path fails. [How a direct link comes without an open port](server.md#direct-links-with-no-open-port) is the same for the server, the colleagues of a project and the machines that hold a file. The agent keeps the list of its links (`banc_link::Links`) and says for each one, as it is now:

- whether it is direct or relayed, and since when;
- its round trip;
- why it is relayed, when that is known: outgoing UDP is blocked here or on the other side, a router gives another port to each destination, the discovery is off, or a direct path is still being looked for.

The log says each try, when the next one is, and each change of way. That of the server says when it shows its address, and its port. `banc doctor` also gives the number of tries and what the server knows of its own way out.

`banc status` shows it for the server and every other machine, the window in the details of the workstation, and `banc doctor` has a line `Link`, which is never a failure. The log and the diagnostics get `link_moved` at each change.

**A change of path cuts nothing.** The connections of Resolve go on over the new path: `dev/direct-links.sh` keeps one busy during all its tests. When a direct path goes silent, iroh gives it up after 8 seconds, and the relay takes over. Its own delay is 15 seconds. Less than 8 would give up good paths: iroh sends something every 5 seconds, and a machine that renders may take a while to answer.

**Back to direct.** iroh looks again by itself once a minute. That is long with Resolve open, so the agent asks sooner: after 1 second, then 2, 3, 5… 12 times in about three and a half minutes, or three times in a minute when nobody uses the link. Then once after 150 seconds, when hosts and routers have forgotten what a bad start left there, and every 15 minutes (30 when nobody uses the link). It never stops: no link stays relayed for a reason that is gone. Each try asks for the public address again, which may have changed, and has both sides send. The count starts again with a new fall, a new link, another network, or when Resolve opens the library or a transfer starts.

**Another network** (sleep, phone, other Wi-Fi) is noticed by iroh, and the address is asked again at once.

The direct path to the server is held all the time: iroh already sent something every 5 seconds on each path, and [the agent stays at 0.05% of CPU or less](measurements.md#lot-819-direct-links-2026-12-25).

**No port asked from the router** (UPnP, NAT-PMP). iroh can do it, and Banc leaves it out: it would keep a port open for incoming calls in the router of each editor's home, for the only case where one router is unpredictable and the other strict. It also brings eight more crates, among them an XML reader for what any device of the network answers.

## Shared library

Resolve reaches the team's PostgreSQL at `127.0.0.2`, port 5432: its window has no port field, and this address leaves `127.0.0.1` to a PostgreSQL already installed on the workstation. The agent listens there and carries each connection to the server, which alone knows where the database is ([the server](server.md#tunnel-to-postgresql)).

```
Resolve ── TCP 127.0.0.2:5432 ── agent ══ iroh, one stream per connection ══ server ── TCP ── PostgreSQL
```

- **Only while Resolve runs.** When the server has a database, the agent looks for Resolve every 10 seconds: no system announces the start of a program. Resolve goes to its last library as soon as it starts and does not try again, so the port listens before it: a connection makes the agent look for Resolve at once, and carries on if it runs. Anything else that connects while Resolve is closed is hung up on, and the server is not called. Every connection ends within 10 seconds of the end of Resolve. Without a database on the server, and on a depot, the agent does not look at all.
- **The iroh connection** is opened by the first TCP connection, directly or through the relay, and opened again after a cut. PostgreSQL connections do not survive a cut: Resolve makes new ones.
- **macOS** only answers on `127.0.0.1`. The service adds the address before listening (`ifconfig lo0 alias 127.0.0.2 up`). It disappears when the Mac restarts, and the service adds it again.
- **Revoked**, the machine closes the port, whatever Resolve is doing. The server has already cut the connections on its side.

`banc-agent status` gives the state in `tunnel`. The window shows it when it prevents joining the library.

| State | Meaning |
|---|---|
| `off` | No database on the server, or a depot, or no team |
| `waiting_for_resolve` | Resolve is closed. The port listens for it, and answers nothing |
| `open` | Resolve runs, the port answers and nothing has failed since |
| `port_taken` | Another program listens on this port. The agent tries again every 10 seconds |
| `port_failed` | The port could not be opened for another reason, written in the log |
| `held` | The library is closed to this workstation by a [change of version](#the-day-the-version-changes) |
| `server_unreachable` | The last connection did not reach the server |
| `database_unreachable` | The server answers, its PostgreSQL does not |

A cut network is only noticed when a connection fails, after iroh's 30 seconds of silence at most.

### Between the Resolves of a project

Two Resolves in one project also [talk to each other](resolve-behavior.md#several-people-in-one-project), at the address from which PostgreSQL sees them, and close the project if they cannot. So each workstation has an address there, and the agents carry what is sent to it (`banc_agent::collaborators`, `banc_tunnel::peer`, ALPN `banc/resolve/1`):

```
Resolve A ── TCP 127.77.0.2:50063 ── agent A ══ iroh, direct or relayed ══ agent B ── TCP 127.0.0.1:50063 ── Resolve B
```

- **The address** is `127.77.x.y`, from the number of the machine on the server (`banc_proto::collaborators::address`). It never changes and is never given to another machine.
- **Only while Resolve has the shared library.** The agent then asks the server for the team, listens on the four ports of each colleague, and connects ahead to those who have the library open. When Resolve closes, nothing is left: no port, no address, no connection. With Resolve closed, this costs nothing at all.
- **Who gets in.** The agent takes connections from the keys of the team only, for the four ports of its own machine only, and leads them to `127.0.0.1` only. Everything else is refused, by the agent itself.
- **From the address of the colleague.** The agent connects to the Resolve of its machine from the `127.77` address of whoever calls, so that Resolve sees the address it finds in the database, and tells two colleagues apart. If the system refuses that address, it connects from `127.0.0.1` as before. Linux and Windows have all of `127.0.0.0/8`; on macOS it is the address already added to listen for that colleague.
- **An absent colleague** has their ports open here all the same, and a connection is cut at once: their address would otherwise lead to the Resolve of this machine, which listens on all of them.

**Which port.** Resolve takes the first free one from 50059, on all the addresses. Windows lets another program have the same port on another address. Linux does not, and macOS does not either between two users, here the service and the person. So on these two systems a workstation gets four ports of its own (`first_port`), and the agent takes those below on the address of its own machine, so that Resolve lands on the first. On Windows everybody is on 50059 to 50062.

| Machine | Its ports |
|---|---|
| Windows | 50059 to 50062 |
| First Mac or Linux workstation of the team | 50063 to 50066 |
| The next one | 50067 to 50070, and so on |

The order is that of enrollment, and a revoked machine keeps its place: a Mac enrolled a second time has other ports. A depot has none.

Once a project is open, the agent looks once at the port Resolve took. If it is not one of the four, `collaborator_port_unexpected` goes to the diagnostics and the window tells the team to close and open that Resolve. That happens when Resolve was already in a project while the service started: an update waits for Resolve to close, but a service restarted by hand does not.

**macOS** only answers on an address that was added. The service adds one per colleague, writes it down first in `addresses.json`, and takes them all back when Resolve closes. After a crash, it takes them back at its next start. It only removes what is in that file.

**When it cannot work**, the library still opens, for one person at a time in a project. The window and `banc who` name what to do: `agent`, a Banc too old on one machine; `server`, a PostgreSQL image without the relay; `port`, as above.

**Two versions of Resolve.** They open the same project, but [refuse to talk to each other](resolve-behavior.md#several-people-in-one-project). As long as two machines in the library have versions whose first two numbers differ, the window, `banc who` and the web admin name the older one and the newer one, and ask to install the same version on both. It is a notice: nothing is refused. A different third number says nothing, since its effect is not known. The server compares (`banc_server::collaborators::older_resolves`), from the inventories: a version just installed counts at the next heartbeat.

**What a compromised server could do.** It gives the list of the team, so it could add a key of its own. That key would reach the four ports of this machine where Resolve waits for its colleagues, while Resolve has the library open: the protocol of Resolve, which Banc does not know. It cannot reach another port or another machine, nor have the agent listen outside `127.77.0.0/16`: the agent checks the list (`Team::is_valid`). Without this, the same server already holds the database of these projects.

**Limits.** 32 colleagues, those with the library open first. 63 Macs and Linux workstations in all, revoked ones included. A machine revoked while a colleague's agent is cut off from the server is only refused once that agent hears of it.

### Latency and cuts

The agent's status carries `latency_ms`, the round trip to the server on the path in use. The connection measures it for its own needs: Banc sends nothing for this. Above 40 ms, the window warns above the projects, before anyone opens one. The limit is fixed (`MAX_LATENCY_MS` in `ui/src/lib/agent.ts`).

When Resolve cannot reach the library any more, the window says so within 5 seconds of the agent knowing it, and the tray icon within a minute. The agent knows it when a new connection of Resolve fails, or when its own connection to the server is lost, after 30 seconds of silence. A cut shorter than that goes unnoticed.

### Joining the library

The window runs `banc-session library` until it says `joined`. The program prints one JSON line per run:

| `state` | What the window does |
|---|---|
| `off` | Nothing: no team, no library on the server, a depot, or no Resolve |
| `joined` | One discreet line, "Revoir les réglages" |
| `resolve_closed` | Asks to open Resolve |
| `settings_pending` | Asks to close Resolve, so that Banc can turn local scripting on |
| `blocked` | Says why, with the tunnel's state in `reason` |
| `not_declared` | Shows the name, address, user and password, with a copy button each, to paste once in Network > Add Project Library |
| `project_open` | Waits for the project to be closed, or offers to save it and open the library |
| `project_not_saved` | The project could not be saved, so it stayed open |
| `not_selected` | Resolve did not open the library. Banc asks again only when the person does |
| `volume_needed` | Asks to synchronize a project first: a person has a disk to choose, and scripting waits for the volume |
| `unverified` | Banc cannot see what Resolve does: it shows the values, and the person says when it is done |

- **A project is never closed unasked**, whichever library it belongs to. Banc selects the library by itself only when no project is open.
- **Before Resolve is asked anything**, Banc checks that a PostgreSQL answers at the end of the tunnel, without giving a name or a password. Resolve could freeze on a library that does not answer.
- **Once.** The answer is kept in `library-joined`, in the user's Banc folder, with the address of the server: another team asks again. Resolve restarting changes nothing.
- **The Banc volume** is created at this point if there never was one and a single [disk](projects.md#choice-of-the-disk) is usable, because Banc only sets [Resolve's preferences](resolve-preferences.md) once it exists.

**Who can read the password.** Every local user of the workstation, through the local endpoint or in the window. These are the company's machines, the editor has to paste it into Resolve anyway, and Resolve keeps it in its own settings. It opens nothing without the tunnel of an enrolled machine, and revoking the machine closes that. The account is not a superuser. The agent and the window write it nowhere, but the copy button puts it on the clipboard. If it leaks, generate another ([the server](server.md#postgresql-for-the-shared-library)), then paste it on each workstation from "Revoir les réglages".

## Inventory

Computer name and OS version are read once at start; the installed Resolve at every heartbeat (a few file reads):

- macOS: `Info.plist` of `/Applications/DaVinci Resolve/DaVinci Resolve.app`;
- Windows: the installed program named "DaVinci Resolve" or "DaVinci Resolve Studio" (`DisplayVersion`, whose `21.1.00014` means 21.1.0 build 14), not its companions such as the Control Panels;
- Linux: the desktop entry and read-me of `/opt/resolve`.

These sources come from section 11 of the plan and must be confirmed on real machines (step 5 of `docs/phase1-checklist.md`).

The inventory also carries the space of the disk that holds the Banc volume, or the store of a depot (`Inventory::storage`), read at the same heartbeat. The agent sends it again only when it is news: the disk was unplugged or came back, its size changed, it became low or stopped being low, or the free space moved by more than 10%. Low is less than a tenth of the disk and less than 100 GiB. A volume created after the connection is reported at the next heartbeat. An older agent sends nothing, and the web admin shows the space as unknown.

## The installer of Resolve

The signed manifest can carry, next to the version of Resolve, one installer per system and architecture: file, BLAKE3 hash, kind (`pkg`, `msi`, `exe` or `run`) and silent arguments. The admin uploads the file. Banc neither ships Resolve nor fetches it from Blackmagic. The window shows all of it before the admin signs. The code is in `banc_agent::resolve_install`.

**What happens on a workstation with another version, or without Resolve:**

1. The agent downloads the installer in advance, whether Resolve is open or not. The packages of the day come first: it stops reading while they are worked on. It asks for free space of 3 times the file, plus what is left to download.
2. The window shows why projects are blocked and offers **Installer cette version**. Nothing starts without this click.
3. The agent waits until Resolve is closed, checks the file against the signed hash, takes the installer out of its `.zip` if it is in one, looks again whether Resolve is closed, and starts it with the signed arguments.
4. It reads the installed version. That decides whether it worked. The exit code only explains a failure.

| State (`InstallerPhase`) | What the window offers |
|---|---|
| `no_installer` | Nothing: the manifest has no installer for this system. As before this feature |
| `newer` | Nothing: the installed version is more recent, and the admin did not allow going back (`allow_downgrade`, a box to tick) |
| `downloading` | The percentage |
| `ready` | Install |
| `waiting_for_resolve`, `installing` | Wait |
| `failed` | Try again, and open the verified installer by hand if it had been started |
| `restart_needed` | The version is right, and Windows Installer asked for a restart. Banc never restarts a machine |

**Where the file is.** In `resolve/<hash>/`, a folder only the system can write to; the agent refuses one that someone else prepared. The hash is checked when the file arrives and right before each launch. On Windows the file stays open without write sharing until the installer has ended. On macOS a `.dmg` is mounted read-only inside that folder and must hold exactly one `.pkg`.

**After a failure, nothing starts again alone.** The attempt is written to disk before the installer starts. It counts for that version, file and arguments: a new manifest that changes one of them gets its own chance. Only a network cut is retried alone, every 5 minutes, from where it stopped.

| A crash or a power cut during | Leaves | At the next start |
|---|---|---|
| The download | `download.part` | It is read again and the download carries on. A wrong hash at the end deletes it and is a failure |
| The wait for Resolve to close | The verified file | The click is forgotten: the window offers the installation again |
| The preparation or the installation | The attempt, marked `interrupted`, and whatever the installer had done | If the version fits, all is well and everything is cleaned. Otherwise the window offers to try again |
| The cleaning | Some files | Cleaned at the next look |

The folder is removed once the version fits, or when the manifest no longer asks for this file.

**Not confirmed on a real machine:**

- Blackmagic documents no silent installation that we found. The arguments proposed by the web admin are only a starting point, and are signed like the rest: `/i /q /noreboot` on Windows comes from a community guide for version 18, `-i -y` on Linux from forum posts for `-i`, and `-y` from nowhere we could confirm. On macOS the agent runs `installer -pkg ... -target /`.
- The Linux installer is an AppImage. It may need FUSE, refuse to run as root without a session, or stop on missing packages.
- What an upgrade does to a Studio license and to a person's settings: we found nothing written about it. Banc touches neither. Try it on a machine that does not matter first.
- A restart asked by a macOS package or by the Linux installer is not noticed.

**Known limits.** The download has no speed limit. A person can still open Resolve once the installer has started. An installation that lasts more than an hour is stopped and is a failure.

### The day the version changes

With a shared library, the version changes on a date signed by the admin. The steps and the cases are in [the server](server.md#changing-the-version-of-resolve). On the workstation:

- **Before the date**, the version required does not move. The next installer is downloaded and checked in advance (`Board::want`). A failure of that download stays silent until the day.
- **The agent asks the server for the step** when it applies a manifest that has a date, and when the server says that the step changed. It asks nothing in a loop. The last answer is kept with the manifest, for a workstation that starts without a network.
- **The window and the tray icon** say what to do: save and quit Resolve, wait for the backup, install, open Resolve first, or wait for the workstation that upgrades the library, by its name. Banc closes nothing.
- **A Resolve that is ahead** of the library never reaches it: the agent closes the tunnel, and the server refuses it too.
- **After the change**, the session helper checks the format of [Resolve's preferences](resolve-preferences.md) again, since the installed version is another one.

## Packages installed without Banc

A build of the manifest can carry up to 8 detection rules (`detect`). They say how to recognize the package when a person installed it before Banc, or without it.

| Rule | On | Holds when |
|---|---|---|
| `file_exists` | all | this file or folder is there. Nothing is said of the version |
| `bundle_version` | macOS | the `Info.plist` of this application or plugin has the version (`CFBundleShortVersionString`, otherwise `CFBundleVersion`) |
| `registry` | Windows | this text value, under `HKEY_LOCAL_MACHINE\SOFTWARE`, has the version. The programs of 32 bits are in `SOFTWARE\WOW6432Node` |
| `ofx_bundle` | all | this plugin is in the OFX folder of the system or a folder inside it, with the version if the rule asks for one |
| `font` | all | this font file is in the folders shared by all users. A font installed for one user only does not count |

`2025.0` accepts every `2025.0.x`, like the version of Resolve. A version that is not made of numbers and dots must be the same text.

**All the rules of a build must hold.** Otherwise the package is not reported as installed:

| Found | Meaning | Required package | Optional package |
|---|---|---|---|
| `right` | Every rule holds | `installed`, left alone | `installed`, left alone |
| `other_version` | All there, at least one with another version | As without rules, see below | Said, not touched |
| `unreadable` | There, but the version or the way to it cannot be read | As without rules | Said, not touched |
| `partial` | Some rules find something, others nothing | As without rules | Said, not touched |
| `missing` | Nothing | As without rules | Not reported |

**Who is believed**, in this order:

1. **The record of what Banc installed.** The rules are not even read for these packages.
2. **The rules**, when the agent understands all of them.
3. **The person who confirmed a manual package.** With rules, "C'est fait" only makes Banc look again: a package that is not found stays to be done. A manual package that is found needs no confirmation.

**Rules only hold work back.** A required package that is not found as asked for is handled as if it had no rule. `copy` and `font` then refuse to replace what Banc did not install, and the report shows the conflict next to what was found. An installer (`pkg`, `msi`, `exe`...) runs, as it always did, and updates the software. Once a person removed what was in the way, the next look forgets the failure and Banc installs the package.

**When.** When the package work runs, and at each heartbeat (5 minutes), when the inventory is read. A package that a person installs, updates or removes is therefore noticed within 5 minutes while the server is reachable. There is no other timer.

**What a rule can do.** The service runs as the system, so rules only read. A path must be the full path of a local file, and nothing in it is expanded (`~`, `%APPDATA%`): the service has no user session. No link is followed below the root of the disk or the folder of the system: give the real path. An `Info.plist` over 1 MB is not read. The report says what was found with one of the words above, never what was read.

**Versions of Banc.** An agent older than these rules ignores them and works as before. An agent that meets a rule it does not know, now or later, handles that package as if it had no rule, and applies the rest of the manifest. Signing is stricter: the window refuses a rule it does not know or finds wrong. A window older than the rules drops them, and shows and signs the manifest without them: update the admin's workstation before using them.

The code is in `banc_proto::detect` (rules and their checks), `banc_platform::detect` (reading), `banc_agent::packages` (decision) and `banc_agent::detect` (when).

## The admin key

On the admin's workstation only, in the window under "Clé d'administration":

1. **Create**: the window generates the key and shows its recovery code, 11 groups of 5 characters. The admin writes it down and types the last group back; only then is the key stored, in the user's keychain (`admin-key`).
2. **Register**: with an admin account of the web admin, the window logs in to the server and sends the public key with a signature that proves it holds the private one. Replacing a key already registered needs the "Remplacer" box: pending invitations then stop working.
3. **Restore**: on a new workstation, from the recovery code. A typo is caught by the checksum.

The server never receives the private key. Phase 2 uses this key to sign the manifest.

## Tray icon

`banc-session` shows an icon in the menu bar (macOS, no Dock icon), the notification area (Windows) or the system tray (Linux). Its menu: the agent's state, "Ouvrir Banc", "Quitter". The state is asked every minute. A conflict between two versions of a file takes the place of the state until the icon is used, and so does a [notification](notifications.md) that the system may not have shown. The service registers it at every start: a launchd agent in `/Library/LaunchAgents` on macOS, the `Run` key of the machine on Windows. On Linux, the package brings the file in `/etc/xdg/autostart`. On Windows a left click on the icon opens the window, and a right click shows the menu. "Quitter" closes it until the next login. A second copy exits by itself, and a copy whose program was replaced by an update restarts.

On Windows it is built as a desktop program: a console program would open a black window at every login. With an argument, it answers in the terminal that started it (`banc_platform::process::use_parent_terminal`), but the terminal does not wait for it. By hand, use `banc`, which does. Any program it starts goes through `process::without_console`.

On Linux the icon follows the StatusNotifierItem and `com.canonical.dbusmenu` protocols (`banc_platform::tray`), spoken directly over the session bus: `tray-icon` needs GTK there, and the D-Bus libraries bring more code than the few messages used. The desktop draws the icon and the menu. KDE Plasma and Ubuntu show it as they are; **GNOME elsewhere (Rocky, Fedora, Debian) needs the extension "AppIndicator and KStatusNotifierItem Support"**. Without it, without a session bus, or while the desktop restarts, the helper does all the rest and shows its icon as soon as something can draw it. It tries a missing bus again once a minute, never more.

## Automatic synchronization

`banc-session` looks for Resolve every 30 seconds, as soon as the workstation has a project, and synchronizes while it runs. See [projects](projects.md#without-anyone-asking). If it is not running ("Quitter"), nothing synchronizes by itself.

## Resolve bridge

`banc-session` is the only program that talks to Resolve. See [the Resolve bridge](resolve-bridge.md). It does so once a minute while Resolve and the tunnel are open, to say [who has a project open](projects.md#several-people-in-one-project), while the window [joins the shared library](#joining-the-library), when a person [opens a project](projects.md#opening-in-resolve), and when a person runs `banc-session bridge-check`, which works next to the running helper.

It also sets the Banc volume and local scripting in Resolve's preferences, with Resolve closed. See [Resolve's preferences](resolve-preferences.md).

## Staying on

The service starts with the machine, before anyone logs in, and restarts after a failure: `KeepAlive` on macOS, `Restart=always` on Linux, failure actions on Windows. On Linux, a service that an administrator disabled stays disabled when the package is upgraded. The window is not meant to stay open: it ends when it closes, and opens from the tray icon.

### A list that launchd keeps

`banc_platform::service::reload`, macOS only. At its start the agent asks launchd which type it runs with. If it is the old one, and the file is right, the agent waits for a quiet moment: three looks in a row, one minute apart, with Resolve closed, no transfer, no update, no installation, and no other program of Banc at work in the last five minutes. Then a job of its own, `com.banc.reload`, takes the service out and brings it back. The service is away for a few seconds. No restart, no password, no question.

A service that does not come back is worse than a slow one:

- the service is not touched if launchd does not answer, if an administrator turned it off, or if anything is not as expected;
- launchd may refuse a start right after a stop: it is tried again every second;
- if the corrected list stays refused, the old one is put back and loaded;
- if nothing works, the job fails, and launchd starts it again until the service is there. A start of the Mac loads the service in any case;
- each version of Banc tries once per Mac. If that did not help, the journal says that the service stays slow until the Mac restarts.

The tests run on a simulated launchd that refuses, delays and forgets. `cargo xtask update-e2e` does it with the real one, on macOS.

## Updates

```
GitHub release ── update.json (signed) + one file per program
    │
    ▼
agent, every hour ── newer version? signature valid? ── no ──▶ nothing
    │ yes
    ▼
announced in the window and the tray icon ── nobody agrees ──▶ nothing
    │ a person clicks "Installer la mise à jour" (a depot does not ask)
    ▼
downloads next to the application, checks each BLAKE3, waits for Resolve to close
    │
    ▼
copy of the old agent, outside the service
    stops the service ▶ replaces the files ▶ starts the service
    │
    ├── the new version answers and stays up ▶ done
    └── otherwise ▶ the old version is put back, this version is not tried again
```

The download site is not trusted: the release key decides, and its private half never reaches the VPS. An old signed version cannot be replayed, since only a newer version is accepted. Everything is written to the agent's logs (`banc-agent-update` for the installation), and the web admin shows each machine's version. `cargo xtask update-e2e` runs this whole path against a real system service, on each OS in CI.

A window left open during an update is still the old program: it offers to reopen itself.

## The banc command

Banc's programs in a terminal: `banc status` on any machine that has Banc, without a path. `banc --help` lists the commands. It shows sentences by default, and what the programs answer with `--json`.

`banc` is a front. It asks the service through its [local endpoint](#local-endpoint), or runs `banc-agent` and `banc-session` as the window does, and decides nothing itself: what is refused in the window is refused here. It runs as the person who types, does nothing more than they already could with the two programs, and never makes another machine do something. It is a program of its own (`crates/banc-agent/src/bin/banc`), so that the service at rest carries none of it.

| Exit code | Meaning |
|---|---|
| 0 | It is done, or all is well |
| 1 | It failed, was refused, or `banc doctor` found a problem |
| 2 | The command is not written correctly |
| 3 | Nothing was done, because nobody agreed |

`free`, `update`, `import`, `review --add`, `review --remove` and `bridge-check` say what they will do, then ask. `add` shows [where each file goes](ingest.md#dropping-anything), then asks. So do the first `sync` or `ingest` of a machine with several disks, because the volume stays on the disk it gets. Without a terminal they do nothing, unless `--yes` is there.

### How it gets there

The service puts it in place at each start (`banc_platform::command`), so a machine updated from a version without it gets it too, with no question asked.

| System | Program | How a terminal finds it |
|---|---|---|
| macOS | `Banc.app/Contents/MacOS/banc` | Link `/usr/local/bin/banc`. The folder is made if it is missing. The link follows an application that was moved, at the next start of the service |
| Linux | `/opt/banc/bin/banc` | Link `/usr/local/bin/banc`: `/usr/bin` belongs to the package manager |
| Windows | `bin\banc.exe` in the folder of the application | That `bin` folder, and nothing else of Banc, at the end of the `Path` of the machine |

- A terminal that was already open on Windows does not see it: open a new one.
- A `banc` that Banc did not make stays where it is. The log of the service says so, and `banc doctor` shows which program answers.
- A failure here is only logged. It never stops the service, nor makes an update go back.
- Uninstalling takes it away: the Windows uninstaller, the removal of the Linux package and `banc-agent service uninstall` do it. Three cases leave something harmless behind: `Banc.app` put in the trash (the link leads nowhere), an uninstaller of 0.17.0 or older used after an update, and an update that brought the command and was put back (the link works again at the next version).

### Several machines, over SSH

Type the command on each machine, or send it there:

```sh
ssh lea@linux-lea banc status
ssh lea@mac-lea /usr/local/bin/banc doctor --json
ssh lea@pc-lea banc sync Film
```

- **macOS** gives a command sent this way a short `PATH`, without `/usr/local/bin`: write the whole path. In a session (`ssh lea@mac-lea`, then `banc`), it is found.
- **Windows**: the SSH server keeps the `Path` of its own start. If it was running before Banc was installed, restart it once (`Restart-Service sshd`).
- **`sudo`** has its own list of folders on some systems, Rocky among them: `sudo /usr/local/bin/banc logs`.
- **What talks to Resolve needs the session of a person**, with a screen: `open`, `bridge-check`, `review`, `versions --publish` and `versions --restore`. From SSH, Resolve does not start or is not reached. Use a terminal on the machine itself, or its remote desktop. The others work from anywhere.
- `banc doctor` warns about the icon for a user who has no session open. That is normal over SSH.
- **On a NAS**, the container has it too: `docker compose exec depot banc status` in the folder of the project.

### Asking for help

`banc report` writes one file: `status`, `doctor`, the last 1,000 lines of the logs, and the last `bridge-check` made by this user. It takes out invitations (everything after the `#` of a web address), keys, tokens, passwords and recovery codes, and cuts hashes to their first characters. Names of people, machines, projects and files stay: read it before you send it.

`banc logs` reads the logs of the service, of its updates and of the helper of this user, in the order of time (UTC). `--follow` goes on as they come.

## Linux packages

Each release has a `.deb` and an `.rpm`, for x86_64 like Resolve. The package brings the service, enabled and started, the window in the applications menu, the `banc://` links and the helper that starts at login. The person opens Banc and pastes the address and the key.

| System | Package | Window |
|---|---|---|
| Rocky Linux, AlmaLinux, RHEL 8 and 9 | `.rpm` | WebKitGTK 4.0 |
| Fedora | `.rpm` | WebKitGTK 4.1 |
| Ubuntu 22.04 and later, Debian 12 and later | `.deb` | WebKitGTK 4.1 |

`packaging/linux/smoke-test.sh` tries Rocky 8 and 9, Fedora, Ubuntu 22.04 and Debian 12. The package has two builds of the window, one per interface of WebKitGTK, and `banc-app` starts the one that the system can run. The agent and the helper only need glibc 2.28. RHEL 10 and its relatives have WebKitGTK in EPEL only: `dnf install epel-release` first, not tried.

### Who writes which file

| Folder | Written by |
|---|---|
| `/opt/banc/package` | The package manager only. Nothing runs from there but the scripts of the package |
| `/opt/banc/bin`, and the link `/usr/local/bin/banc` | Banc only: the programs that run, and [the command](#the-banc-command). The package manager does not know them |
| `/etc/systemd`, `/usr/lib/systemd/system/banc-agent.service` | The unit belongs to the package. Banc writes no second one, and removes the one that `banc-agent service install` made before the package |

So the automatic update stays the same as on macOS and Windows: signed, agreed by a person, put back when the new version does not answer. The package is only another way to bring a version. After an installation or an upgrade, its script runs `banc-agent package-setup`, which compares the two folders:

| The package brings | What happens |
|---|---|
| A newer version, or nothing is installed | Installed at once, and the service restarts |
| A newer version while Resolve is open | The agent installs it once Resolve is closed, with the same way back as an update |
| The same version | Installed again, for a damaged file |
| An older version than the one Banc installed | Kept as it is, and the package manager shows it: "is kept". An `apt upgrade` or a `dnf reinstall` never brings an old program back |

Only the updates that the agent installs are put back by themselves. A package installed while Resolve is closed replaces the programs directly, as package managers do: if that version does not start, install the previous package after removing this one.

To really go back to an older version, remove the package, then install the older one.

Removing the package stops the service, the helper and the window, and deletes the programs. It never deletes the state and the key of the machine (`/var/lib/banc`), the logs, nor a file of a project: installed again, the workstation is still in its team. `apt purge` does the same, and prints where these files are. To delete them, first revoke the machine in the web admin, then delete `/var/lib/banc` by hand.

## Resource use at rest

See [measurements](measurements.md). The latest Linux run measured the agent at 6.6 MB alone and 12.7 MB connected, and the session helper at 6.0 MB with its icon.

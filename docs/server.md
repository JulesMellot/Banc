# The server

This guide covers setup and enrollment. See [team diagnostics](diagnostics.md) for the VPS journal and export, and [peer files](peer-files.md) for the file catalog.

## Language

The web admin, invitation and export pages follow the browser, and use English for a language that Banc does not have. Choose a language on the sign-in page or at the top of the admin. The choice stays in this browser on this origin. Banc never sends it to the server.

In **Settings** → **Notifications**, choose **Team message language** for the webhook. The server stores it with the address. Existing teams keep French until an admin changes it.

## Parts

One process, three listeners:

| Part | Default address | Role |
|---|---|---|
| HTTP API and web admin | `127.0.0.1:8080` (TCP) | Enrollment, server information, admin |
| iroh endpoint | UDP, another port at each start in the Docker image; 443 with `BANC_PUBLIC_IP` | Control channel with the agents (ALPN `banc/control/1`), tunnel to PostgreSQL (`banc/tunnel/1`), file cache when it has a quota (`banc/cache/1`, `banc/blobs/1`), and the exports of the [links](#links-to-watch-an-export), read from the depot |
| iroh relay | `127.0.0.1:3340` (TCP), reached through the HTTP port | Relay of the team's iroh traffic, enrolled machines only |

The server runs in Docker (`packaging/server/README.md`). TLS is terminated in front of it, by Coolify's proxy or by the Caddy of `packaging/server/compose.yaml`. The HTTP port carries everything: the API, the web admin, and the relay's `/relay`, `/ping` and `/generate_204` paths, which it forwards to the relay's local listener. UDP 443 does not have to be published: agents reach the server through the relay, then [directly](#direct-links-with-no-open-port).

The server keeps in `data_dir` (the `banc-data` Docker volume):

- `banc.sqlite`: the database;
- `cache/`: the files that wait for the depot, only with a [quota](#file-cache);
- `server.key`: its iroh key, mode 0600. The VPS has no keychain;
- `setup-token`: present only until the first admin exists;
- `packages/`: the files of the packages;
- `backup/`: the last encrypted backup, until every depot has it.

At rest the release build uses 13.4 MB of resident memory and no CPU (see `docs/measurements.md`).

## PostgreSQL for the shared library

Two optional containers next to the server, from one image (`packaging/server/postgres/`, tag `latest-postgres-18` of the server's package): `banc-postgres`, PostgreSQL 18, and `banc-postgres-backup`, its hourly backups. They exist only with `COMPOSE_PROFILES=collaboration`. How to turn them on, back up and restore: [`packaging/server/README.md`](../packaging/server/README.md).

- **Address**: `banc-postgres:5432`, from the server's container only. No port is published. `compose.yaml` puts the two on an `internal` network that Caddy does not join. The platforms' `docker-compose.yml` uses the project's own network instead: a second network on the `banc` service could send Coolify's proxy to the wrong one.
- **One account, one database**, both named `banc`. The account owns its database and is not a superuser: a workstation cannot run a program on the server through it. The superuser only answers on the Unix socket, whose volume the backup container shares.
- **Password**: 40 hexadecimal characters generated at the first start, in the `password` file of the `banc-postgres-secret` volume. Its group, 10001, is the server's, so the server reads it through a read-only mount of that volume, and no other account can. Both images create the folder with the same rights, because a new volume takes those of the first container that mounts it. Deleting the file and restarting `banc-postgres` generates another, which the server hands out at the next request.
- **Volumes**: `banc-postgres-data`, `banc-postgres-secret`, `banc-postgres-socket` (nothing to keep) and `banc-backups`, which the server reads for the [backup on the depot](#backups-on-the-depot). `banc-postgres-backup --loop` opens to group 10001 a volume made before that.
- **Relay** (`banc-library-relay`): a small program of ours beside PostgreSQL, on the `relay.sock` socket of the same volume. See [An address per workstation](#an-address-per-workstation). PostgreSQL does not wait for it.
- **Major versions**: the image's tag names it, because PostgreSQL 19 cannot read the files of 18. Moving on goes through a backup and a restore.
- **Memory**: PostgreSQL is limited to 1 GB. See [measurements](measurements.md).

Not confirmed on a real Resolve: that it accepts an account that is not a superuser. If it does not, PostgreSQL's log says what was refused.

## Joining the team

```
admin's Banc app        web admin              server                      agent
      │                     │                     │                          │
      │ PUT admin-key ──────────────────────────► │ public key only          │
      │                     │ POST invites ─────► │ token hash stored        │
      │                     │ ◄──── link + key    │                          │
      │                     │                     │                          │
      │                     │   banc://join?u=…&k=<token>&a=<fingerprint>    │
      │                     │ ─────────────────────────────────────────────► │
      │                     │                     │ ◄──── POST /api/v1/enroll│
      │                     │                     │  token + machine key,    │
      │                     │                     │  signed by that key      │
      │                     │                     │ ────► admin key, server  │
      │                     │                     │       iroh id, relay URL │
      │                     │                     │                          │ checks admin key
      │                     │                     │                          │ against fingerprint
      │                     │                     │ ◄════ iroh banc/control/1│
      │                     │                     │  hello, then heartbeat   │
      │                     │                     │  every 5 minutes         │
```

1. **Admin key.** The admin's Banc application generates the key pair, keeps the private key in the keychain and sends the public key with a signature that proves possession (`AdminKeyRegistration`). Replacing a registered key requires `replace: true`; pending invitations then become obsolete.
2. **Invitation.** 32 random bytes, single use, valid 7 days. The server stores the BLAKE3 hash of the token only, so the link is shown once. For a person, it leads to [a page that helps to install Banc](#the-page-of-an-invitation). For a depot, it is a `banc://` link to paste. The link carries the fingerprint of the admin key: the first 16 bytes of a BLAKE3 key derivation of the public key, in base32. The key to copy is `<token>-<fingerprint>`.
3. **Enrollment.** The agent generates its machine key, signs the token and its public key with it, and posts the request. The server consumes the invitation and records the machine in one transaction. A key already known, even revoked, is refused: a machine that comes back enrolls with a new key.
4. **Control channel.** The agent connects to the server's iroh endpoint. The handshake proves the machine key; the server closes any connection from a key that is not enrolled or is revoked. The agent says hello with its version and inventory (hostname, OS version, Resolve), then sends a heartbeat every 5 minutes and a report when the inventory changes. Three missed heartbeats close the connection.
5. **Revocation.** The admin revokes a machine: its connection is closed at once, the relay refuses it, and it cannot reconnect.

### The role of a person

An invitation carries one of four roles, copied to the machine: admin, editor, colorist or camera (`PersonRole`). An admin changes it later on the page of the machine. The workstation hears of it at once, on the open connection (`ServerMessage::Person`), or in its next welcome, and a line of the journal keeps who changed it.

**What a camera assistant may ask** is in `camera_may` (`banc_server::projects`), where every request is named: bring files, create a project, look, restore a revision. The server refuses to retire a file, to publish a version, to prepare an archive, and everything that happens in Resolve. It also refuses the password of the library, its tunnel, and asking for a render or making one. Archiving, erasing and signing never depended on this role: they take the session of the web admin or the admin key.

**The way back to an editor loses nothing.** The other way, a Resolve that already has the library open keeps it until its connection ends: a project must not lose its database because of a click. A render already asked for goes on.

**Versions before this role** read `editor`, with the true role beside it in `person_role_exact` (`banc_proto::machine::person`): an unknown role would make them refuse the enrollment once the invitation is used, or their own `agent.json` after an update that was put back. Reading an unknown role gives an editor, and never an error. A new role takes the same way.

### The page of an invitation

`https://julesmellot.github.io/Banc/#u=…&k=…&a=…` holds the same values as `banc://join?u=…&k=…&a=…`. The page (`ui/src/invite`) recognizes the computer, gives the right installer, copies the invitation in the same click, and opens Banc with the `banc://` link. `banc_proto::invite` reads both links, in Rust, and `ui/src/lib/invite.ts` does on the page: `crates/banc-proto/tests/invitations.json` keeps them in agreement.

**It is not on this server, on purpose.** The page hands out an installer. A compromised server that served the page could hand out another one, and the signature of the manifest would protect nothing. The page and the installers come from the same place, GitHub, where a Banc server has no access. The admin sees the address of the page at the start of the link, and should see this one.

- The invitation is in the fragment of the address, after `#`. A browser never sends that part, neither to GitHub nor in a `Referer`. The page asks nothing to anyone once loaded, keeps nothing of the invitation, and its policy (`Content-Security-Policy`) forbids any connection.
- GitHub Pages sends no headers of our choice, so the policy is in a `<meta>`. What only a header can do is missing: another site could show the page in a frame.
- The installers are written in the page when it is built, from the files of the release. No API is called when it is read.

**A dead link is never given.** Before each invitation of a person, the server loads the page (5 seconds at most, without the invitation) and looks for its mark, `<meta name="banc-invitation">`. If it is not there, the link is a `banc://` one, the answer says `page_missing`, and the web admin tells that it only works where Banc is installed. The server also writes `invite_page_missing` in the journal.

`invite_page` in the configuration gives the address of the page. Without it, invitations are `banc://` links. The Docker image sets the address above: `BANC_INVITE_PAGE` changes it, and `off` turns it off.

#### The home page

The same address without anything after `#` shows the home page: what Banc is, one day of an invented team as a timeline, and what it changes for a team. It has no field for an invitation and no installer: the link received does that. `pageState` in `ui/src/lib/invite.ts` decides: a damaged link always gets its error, never the home page.

- It is the same page that reads invitations, so the same rules hold: no request, no script or picture from elsewhere, the same policy.
- The only thing kept in the browser is the language, once chosen (`banc-language`). Without a choice it follows the browser.
- It is a file apart, which an invited person does not load.
- The preview of a link (`og:` tags, `ui/src/invite/preview.png`) is the same with and without an invitation: whoever fetches it never sees the fragment. `preview.html` beside it is its drawing.

## Direct links with no open port

A link starts through the relay, then becomes direct, between a workstation and the server as between two workstations. No port is open anywhere: both sides send a packet to the other at the same moment, and each router lets in what looks like an answer. iroh does this by itself, on one condition: each side must know the address that its router gives it. The relay of the team cannot tell, since only HTTPS reaches it.

So the server and the workstations (`banc_link::Discovery`) ask an outside service. By default:

| Service | Run by |
|---|---|
| `use1-1.relay.n0.iroh.link`, UDP 7842 | n0, the authors of iroh, on the American East Coast |
| `usw1-1.relay.n0.iroh.link`, UDP 7842 | n0, on the West Coast |

They also have one in Europe, `euc1-1`, and one in Asia: on 2026-12-25, neither answered this question from the network of the tests. A service that is silent costs 3 seconds at each question. The distance does not matter otherwise, since nothing else goes there.

- **What they see**: a public IP address, a port and the time. Not a name of the team, nor an iroh key, nor the domain of the server, nor who talks to whom.
- **What they never get**: traffic. They also offer a relay, which Banc cannot use: they are in the relay map of iroh for the time of one question only, and their name answers for it alone. So iroh does not open their HTTPS port and cannot choose one as its relay, which `crates/banc-link/tests/discovery.rs` checks, also when the relay of the team is slow or absent.
- **Two of them**, for when one is down, and to know whether the router gives the same port to everyone. If it does not, a direct link is rarely possible. Only over IPv4: an IPv6 address is already public.
- **When**: at the start, after a change of network, and when a link falls back to the relay. As long as one stays relayed, the machine asks again, at the end every 15 to 30 minutes.

**The server sends first.** A VPS often has no firewall. Its system then notes each packet from outside that nobody expects, and for 30 seconds and more it gives another port to what the container of Banc sends to the same place, so that the two never meet. So the server keeps its address for itself. A workstation says where it is through the relay, iroh on the server sends to it, and only then the workstation (`Request::Calling`) has the server show its address for two seconds.

The server of 0.22.0 to 0.24.0 did not do so: `Discovery::called` was only set in the simulation, never in `banc-server`, which showed its address to everyone all the time. On a host without a firewall, workstations stayed relayed for good although their network was fine. `Registry::new` now sets it, and `a_call_has_the_other_relayed_machines_call_too` checks the real server.

That alone is not enough with several machines. iroh shows an address to every connected machine at once, and gives it to one that connects at that moment. Such a machine would send first and spoil its own way in, and each of its tries would renew the trace. So nobody learns the address before the server has sent to them:

- before it shows its address, or asks for it, the server has every relayed machine call (`CallsWanted`). It waits 2.5 seconds at most for them, and 8 for one that just arrived;
- while the address is in sight, it ignores the first packet of a machine that has not called (`Discovery::admits`). iroh sends it again within a second or two. The same goes from the start until the first question is over;
- it listens on another port at each start, unless `BANC_PUBLIC_IP` says that one is published. What the host remembers of the container before, or another program on UDP 443 (the proxy of Coolify, for HTTP/3), is then never in the way.

`BANC_ADDRESS_DISCOVERY` changes them, for the server and every workstation: `off` for none, or up to four names separated by commas, each with an optional port. A service must speak the address discovery of QUIC as `iroh-relay` does. The server gives the list to the agents in the welcome (`discovery`), and tells them what it knows of its own router (`Outside`), only to say why a link is not direct.

```toml
[iroh]
address_discovery = ""      # empty: the two above
```

**Seeing it.** `banc-check-udp`, in the container of the server, asks the services once and says whether UDP goes out and whether they saw the same port. It changes nothing. The web admin shows on the page of a machine whether its link is direct, since when, and its latency; `banc status`, `banc doctor` and the window do so on [the workstation](workstation.md#direct-or-relayed).

**When it cannot work**, nothing is said to the editors and everything goes through the relay, as before: a firewall that stops outgoing UDP, or two routers of which one gives a new port to each destination and the other is strict.

**What a compromised server could do.** It chooses the services and gives the addresses of the colleagues. The agent takes four names at most, never an IP address in their place, and drops a name that leads to a private address, a loopback or a link-local one. Of the addresses of a colleague it keeps eight at most, public, or in the same private range as this machine (`192.168.0.0/16`, for example), and with a port above 1023 (`direct::callable`). What remains is a few small UDP packets towards a public address. One limit: two machines of the team also exchange addresses inside their own encrypted connection, in iroh, where Banc does not filter them. That takes a key of the team, and never the server alone.

## Tunnel to PostgreSQL

The shared library of Resolve is a PostgreSQL database that only the server can reach. Workstations go through a tunnel (`banc-tunnel`; the other end is in [the workstation](workstation.md#shared-library)). It is off until the configuration names the database:

```toml
[collaboration]
# PostgreSQL of the shared library, host:port, as this server reaches it.
# A name is looked up at each connection. Without this key, no tunnel.
postgres = "banc-postgres:5432"
# The relay beside PostgreSQL, which gives each workstation its own address.
# Without it, two people cannot have the same project open.
relay = "/var/lib/banc-postgres/relay.sock"
# File holding the password of the library's account. The library is off until
# this file exists. Without this key, the library is on at once, and Banc does
# not know its password.
password_file = "/var/lib/banc-postgres/password"
# Backups of the library, and the file that asks for one now.
backups_dir = "/var/lib/banc-backups"
dump_request = "/var/lib/banc-backup-requests/library"
```

`banc-postgres:5432` is the database of the Compose setups (above); next to a server without containers, `127.0.0.1:5432`. The key holds an address only: no user, no password, no `postgres://`. The server starts whether the database answers or not.

In Docker, `packaging/server/entrypoint.sh` always writes these keys. Without the `collaboration` profile the password file never appears, and the library stays off. The server looks for it every 10 seconds, a single file lookup, and stops looking once it is there: turning the profile on needs no restart of the server. It then tells the connected agents (`library_available` on the control channel) and writes the `library_available` event. Turning the profile off again leaves the file in its volume, so workstations are still offered a library, whose database is unreachable.

- **One destination.** Each TCP connection of a workstation is one iroh stream, and the server connects every stream to this address. Nothing in the protocol lets a workstation name another one.
- **Who may open one.** An enrolled machine that has not been revoked, checked against the database when the tunnel opens and each time a machine is revoked. A revoked machine loses its connections to PostgreSQL at once.
- **Closed during a change of version.** See [below](#changing-the-version-of-resolve): `library_held` in the diagnostics.
- **Limit.** 32 connections per tunnel. PostgreSQL accepts 100 in all by default.
- **Diagnostics.** `tunnel_opened` and `tunnel_closed` per workstation, `tunnel_refused`, and `tunnel_failed` with the fault `database_unreachable` when PostgreSQL does not answer.

The agents learn from the welcome of the control channel (`tunnel: true`) that there is a database. They are not told which.

### An address per workstation

The Resolves of a project [look for each other](workstation.md#between-the-resolves-of-a-project) at the address from which PostgreSQL sees them. A connection made by this server has the server's address, the same for everyone. So the server goes through `banc-library-relay`, which runs in the container of PostgreSQL: it connects from the address it is given, and Linux gives the whole of `127.0.0.0/8` to a program that asks.

- **The address is the server's choice**, from the number of the machine whose key opened the tunnel. The protocol of the tunnel has no field for it.
- **Only this server reaches the relay**: a socket file in a folder closed to every account but PostgreSQL's and group 10001. It leads to `127.0.0.1:5432` and nowhere else.
- **The password is still asked.** `pg_hba.conf` trusts no address, `127.0.0.1` included.
- **Nothing to set.** No new network, port, volume or right: the volume of the password was already there, and the containers stay read-only and without capabilities.
- **Without the relay**, an older PostgreSQL image for example, the server connects by itself as before, and says so once (`library_shared_address`). The library works, for one person at a time in a project.
- **Older agents** use `banc/tunnel/1` and keep the shared address. Those that carry the connections between Resolves use `banc/tunnel/2`.

The server also tells an agent who is in the team and who has the library open (`Request::Collaborators`), and announces each change. Nothing of it is stored: `banc_server::collaborators`.

### The library's password

A workstation asks for it on its authenticated connection (`library_password`, an extra stream of `banc/control/1`), only when a person opens the four values in the window. The server reads the file at each request and keeps nothing. It refuses a depot and a machine that is not enrolled or is revoked. Each delivery is written in the journal (`library_password_sent`, with the machine), and an unreadable file too (`library_password_failed`). The password itself is in no event, log or error: its type, `banc_proto::library::Password`, does not print it. The web admin never shows it.

## Backups on the depot

What to do with them is in [`packaging/server/README.md`](../packaging/server/README.md#backup-on-the-depot). This is how they are made (`banc_server::backup`, `banc_backup`).

**When.** Once a night after 02:00 UTC. At once when the first depot joins, when the admin key changes, and when a depot says that its copy of the last one is gone. A failure is tried again after an hour. Nothing is made without an admin key or without a depot.

**The database** is copied with `VACUUM INTO`, through a read-only connection of its own: in WAL mode the server goes on writing meanwhile, and SQLite reads page by page. The copy passes `integrity_check` before it is used. It is in clear in `data_dir/backup` for the time of sealing it, in a folder that only the server reads, and is deleted then, at a failure, and at the next start.

**The library.** The server mounts the `banc-backups` volume read-only and takes the last finished file. It only asks for a new one before a [change of version](#changing-the-version-of-resolve). `Good::library` carries that file's own date.

**The seal.** HPKE (RFC 9180, base mode, X25519, HKDF-SHA256, ChaCha20-Poly1305), from the `hpke` crate. The recipient is the admin key: its Ed25519 public half converts to X25519 the way libsodium does, and using one key for both has been analyzed ([eprint 2021/509](https://eprint.iacr.org/2021/509)). The server makes a new key pair for each backup and forgets it, so it cannot open its own. The label `banc/backup/1` and the admin key are bound to the context. The content goes in chunks of 64 KiB, numbered by HPKE, and the last one is marked: a cut, reordered or changed file is refused. Sealing proves nothing about the author, since the public key is enough to do it. A forged backup would give a server that no machine recognizes, unless its author also has `server.key`.

**The depot fetches.** The server sends a notice (`backup_ready` on the control channel), and the depot asks which backup is the last, then downloads it on `banc/packages/1`. That protocol only gives it to an active depot, and a workstation gets the answer of a file that does not exist. A cut download resumes. The depot syncs the file, reads it back from the disk, compares its BLAKE3 hash, gives it its name, applies the retention, then confirms. A backup is never in the catalog.

**What a cut leaves.** During the copy or the sealing: temporary files, deleted at the next start, and the previous backup still counts. During the download: a partial file, resumed. Between the name and the confirmation: the depot confirms at the next connection. The server deletes its own copy only once every depot has confirmed.

**For other code**: `backup::last_good(&db)` gives the last confirmed backup and its date. `backup::now(&state, patience)` makes one and waits for the confirmation, or says why not. An operation that needs the library as it is now asks for a dump first (`backup::ask_for_dump`), waits for one that began late enough (`backup::dump_after`), and compares `Good::library`.

**Restoring** (`banc-server --restore`, `backup::restore`): the opened parts are checked and staged in `data_dir/restore`, and take their place at the next start, before the database is opened. The old files move to `before-restore-N`. A cut in the middle goes on at the next start. The `restores` table gives the catalog a new epoch: the workstations then announce their files and read the projects again from the beginning, since revision numbers may have gone back.

## Changing the version of Resolve

A newer Resolve upgrades the shared library when it opens it, and an older one can no longer read it. Only a backup brings it back. So the team changes on one day, in one order (`banc_server::switchover`). The decisions are pure functions in `rules.rs`; `rows.rs` keeps the change in the `switchovers` table, so that a restart loses nothing. How the admin does it, and how to go back, is in [the guide](../packaging/server/README.md#changing-the-version-of-resolve).

The signed manifest keeps `resolve`, the version required now, and adds `resolve_next`: the next version, its installers and the date (`at`). A shared library never changes its version another way: a manifest that changes `resolve` directly is refused (`resolve_needs_date`).

| Step | What happens | How it goes on |
|---|---|---|
| `planned` | Everyone works. The workstations download the next installer | The date has come, and an admin key, a depot and its connection are there |
| `closing` | The window and the tray icon ask people to quit Resolve. The tunnel lets nobody new in. Whoever is in may finish, and Resolve may open more connections | No connection for 60 seconds |
| `backing_up` | Nobody gets in. The server asks PostgreSQL's container for a fresh dump, puts it in a backup, and waits for the depot | The depot confirms a backup whose dump **began** after the last connection closed |
| `open` | The next version is the required one. Each person clicks to install it | The first workstation that has it opens the library |
| `upgrading` | Only that workstation gets in. The others are told its name | It says that the library is open in the new version, or the admin confirms it |
| `done` | Every workstation with the new version gets in | The admin publishes the new version as `resolve`. The draft is ready |
| `cancelled` | The team keeps its version. The same version needs another date | |

**Closing a project is not enough.** Resolve keeps its connections to the library until it quits, and the server only sees connections. That is why the text says to quit Resolve.

**Without a backup confirmed by the depot, the change does not start.**

| Case | What happens, and why |
|---|---|
| No admin key, no depot, or the depot is off at the date | Nobody is asked to close: that would stop the team for nothing. The web admin says what is missing. The change begins by itself once it is there |
| The depot goes away while people close | Back to `planned`. They work, and are asked again when it is back |
| The depot goes away, or refuses the backup, once the library is closed | Tried again every minute, for 90 minutes. Then the library opens again on its version, and nothing starts again before the admin clicks **Recommencer**. The team is not stopped a whole night for a NAS |
| No fresh dump | The same 90 minutes. A container older than the requests makes one every hour, which is enough |
| No shared library | There is nothing to protect: at the date, `done` at once. No closing, no backup, no turn. The depot is not needed |
| A person does not quit | The server waits, without a limit, and cuts nothing: their work may not be saved. The web admin shows who. The admin calls them, postpones or cancels. If nobody can reach the machine, revoking it closes its tunnel |
| The server restarts | The step is in its database. For 60 seconds it supposes that everyone was in the library, so people who were working get back in while `closing`, and it does not take an empty list for an empty library |
| The clock of the server goes back | The library counts as closed again now. A dump made before is not accepted |
| The clock of a workstation is wrong | It reads the signed date itself, with 5 minutes of tolerance. If it is late, the change waits there, and the window says to set the clock. If it is early, nothing happens: the server's word is also needed |
| The upgrading workstation goes away for 10 minutes | Another updated one may take its turn. The admin sees it |
| A workstation was off during all of it | It learns the step when it connects. It cannot reach the library, says why, and downloads the installer. A click installs it |
| A workstation has the next version too early | It is kept out of the library, by its agent and by the server, until `open` |
| An agent older than this feature | It ignores the unknown field and keeps `resolve`: it never installs early. After the change the server keeps it out, and its window only says that the server cannot be reached. Once the admin publishes the new version as `resolve`, it follows as usual |

**Renders of the queue wait** from `closing` to `done`: the server hands out no job, and the session helper starts no Resolve. A render must not be the one that upgrades the library, with nobody there to answer Resolve.

**The fresh dump.** The server cannot reach PostgreSQL's container, and has no Docker socket nor superuser. It writes one file, in the volume `banc-backup-requests`, that `banc-postgres-backup` mounts read-only. That container looks at the date of the file every 10 seconds, and at nothing else in it. The dump is kept under a second name, `...Z-before-switchover.backup`, that the hourly retention leaves alone: the last three stay.

**What a lying server can do.** The version, its date and its installers are signed by the admin. The server's own word (`Notice`) is not, and can only hold a workstation back: `banc_proto::switchover::in_force` ignores it before the signed date, or for another change than the signed one. And nothing is installed without a person's click. So a server that lies can:

- delay the change for ever, or keep people out of the library, which it could do anyway by stopping;
- say `open` after the signed date without any backup. The agent cannot check this: the backup is sealed for the admin key, and a statement of the depot would reach the agent through the same server, which chooses who is a depot. The same server holds the database and could erase it without a change of version. The defense is the copies on the depot, that the server cannot delete.

**Never run on a real Resolve or PostgreSQL upgrade**: what Resolve asks before it upgrades a library, how long that takes, whether it keeps its connections meanwhile, and whether the bridge still answers in the new version. If it does not, the server never hears that the library is upgraded, and the admin says so with **La bibliothèque est à jour**.

## Render queue

The jobs are in `render_jobs`. The server chooses a machine and keeps the leases, but never sends a job: machines come and ask. See [the render queue](render-queue.md). A failure of the queue itself is `render_queue_failed` in the diagnostics.

## Can something be lost today

The first page of the web admin answers this question (`banc_server::safety`, and `verdict` in `ui/src/lib/overview.ts`). It is information only: nothing there deletes, moves or asks for a file.

**The answer.** *Yes* when a loss is one failure away: a content that no machine has, a damaged one, a rush in one place, other work in one place outside the depot, no good backup of the server. *We do not know* when the facts are missing: a copy that nobody can promise, or a list that did not load. *No* only without any of these. The backup and the damaged files come from `GET /api/v1/admin/backups`, never from a second computation. A disk nearly full or unplugged asks for attention, but is not a loss.

**What must be kept.** The current files of the projects, and their versions. Retired files and replaced revisions are left out: they stay where they are, but nobody works with them, and they would hide what matters. One content in two places counts once, as the more important of the two.

| Content | Safe with |
|---|---|
| Rush (`01_RUSHES/`) | Two machines. One depot when the workstations [left it there on purpose](#can-something-be-lost-today): told, but no alert |
| Other media, exports, versions | The depot, or two machines |
| Proxy | Nothing: it is made again from its original |

**What a copy is.** The catalog holds what a machine *said*. Its line counts while something still speaks for it (`safety/rules.rs`):

- the machine was heard in the last 48 hours for a depot, 7 days for a workstation, and since this server was last restored from a backup;
- its disk is not unplugged;
- for a depot, the file was received or read again in the last 90 days.

The others are shown as **Pas sûr**. A freed file has no line any more, a damaged copy does not count, and the cache of the VPS is never a copy.

**A rush left to the depot on purpose** (`Standing::Offloaded`). A workstation that [frees a rush](projects.md#freeing-space) often leaves the depot with the only copy. The team chose it, so it is no alert: the first page says on a quiet line how many there are, and that a failure of the NAS would lose them. The answer stays *no*, under the title "Tout est à sa place" instead of "Tout est à l'abri". The list of files shows them last, apart, and the page of the NAS says the same.

`blobs.offloaded_at` remembers it. The release that takes the content away from the last workstation writes it, in the same transaction. The first workstation that announces the content again clears it. It only excuses a rush with one copy, on a depot, that counts today, and that no depot found damaged. In doubt, the alert:

| What happened | What the page says |
|---|---|
| Fetched again by a workstation, then lost in another way | Alert |
| Freed by one workstation while another one still had it, and that one lost it later | Alert: nobody chose to leave the depot alone |
| Freed before the server had this column | Alert, until a workstation fetches it and frees it again |
| Depot silent, unplugged, or file not read again for 90 days | Alert |
| Found damaged on a depot | Alert. Quiet again once the depot has a good copy, unless a workstation had to bring it |
| Used by several projects | One content, one answer: a release takes the copy away for all of them |
| Server restored from a backup | Alert until the depot is back. The mark is in the backup. A rush freed after that backup is an alert |

It changes nothing else: neither the rule to format a card, nor what may be deleted.

**What the server cannot know.** A file that a workstation has not published yet: the page says so. A file deleted by hand on a workstation counts until that workstation announces it. The copies of the workstations are never read again, only those of the depot.

**The cost.** One look streams the files and the locations in the order of their content, and keeps one page of 50 results, worst first. It follows the indexes and sorts nothing, so it needs no temporary file. It runs on a read-only connection of its own, one at a time, so agents never wait for it ([measurements](measurements.md)). The web admin asks once when it opens, on any page, since its menu says how many things there are to see. Then only the pages that show copies ask again, after 5 minutes, while their tab is visible. Nothing is computed while nobody looks.

**The rest of the pages** follow by themselves: the lists are read again every minute while the tab is visible, but not while a person fills in a form, answers a question or sends a file (`ui/src/admin/Shell.svelte`).

**The disks.** The agent puts the space of the disk of the Banc volume, or of the store of a depot, in its inventory. See [the workstation](workstation.md#inventory).

## What a depot holds

The page **NAS** of the web admin (`banc_server::depot`, `ui/src/lib/depot.ts`) shows the disk of a depot, what takes its space, and its files in the folders of the projects. It only reads, and it asks the depot for nothing: there is no message for it, so the server gets no way to make a depot do something.

**Where the facts come from.** A depot keeps files by hash and does not know the folders. They come from the projects. The depot says what it received, what it read again, what it lost and what it found damaged, and each word reaches the catalog. What Banc did not put there is only a figure, "Autre chose sur ce disque": the used space of the disk, minus what is known. It moves by steps, because a depot only sends its space again after a change of a tenth. An older depot does not send it: the page says so, and shows the rest.

**What a file says** (`depot/rules.rs`). Whether a copy counts is decided by `safety::rules`, as for [the first page](#can-something-be-lost-today), never by a second rule.

| State | Meaning |
|---|---|
| Held | The depot has a copy that counts |
| Unsure | It said so, but nothing confirms it any more |
| Coming | Not there. The depot and a machine that has the file are connected |
| Waiting | Not there. The depot, or every machine that has the file, is off |
| Damaged | The copy of the depot is damaged, and no other one is known |
| Missing | No machine has it |

A rush that only this depot has gets a sentence more, on its page and on the page of the depot: an alert, or a quiet line when it was [left there on purpose](#can-something-be-lost-today) (`safety::standing_of`).

The cache of the VPS is a place that a file can come from, never a copy. What is expected is what must be kept: current files and versions. Retired files and replaced revisions only count in the space.

**A depot that is off** promises nothing. The page then begins with "On ne sait pas", and says when the depot was last seen.

**The space** counts each content once. A content of several projects has its own line, and so has one that no project uses.

**The cost.** Lists come 200 lines at a time, folders first. Folders, sizes and counts are worked out from the paths at each look, on the connection of `AppState::read_apart`. By name, the next page starts from the index and reads only its own lines. By size or date, each page reads the folder again. See the [measurements](measurements.md). The first page of a folder is read again every minute while it is shown, the space every 5 minutes.

## Archived and erased projects

`banc_server::archive` says where a project stands and puts it away. `banc_server::erasure` deletes the content of an archived one. What people see is in [projects](projects.md#archiving-a-project).

**Archiving** is reversible, deletes nothing and needs an admin session only. The server looks again in the transaction that archives: a list that changed since the admin read it is refused (`archive_blocked`, `archive_changed`).

**Erasing** cannot be undone, so the server cannot decide it. The window that holds the admin key asks what would go (`/api/v1/erase/look`), signs an order that holds the digest of that exact list (`banc_proto::erase`, domain `banc/erase/1`), and sends it. The order is good for 5 minutes at the server. In one transaction, the server compares its own list with the signed one, removes the files, revisions, versions and jobs of the project, and keeps the list for the depots. A content that any other project uses, in a current file, an old revision, a retired file or a version, is never in the list. What the cameras wrote in a clip goes with its content. The project keeps its line and its name: the name is a folder on the workstations.

What the depots do is in [peer files](peer-files.md#erasing-on-the-depot).

**After a restored backup** that is older than an erasure, the depot tells the server what it deleted. The signed order comes back with it, and the server carries it out again. If the project is not archived there any more, or if its list is no longer the same, the server keeps the project and only withdraws the depot from the files that it does not hold any more. A project that comes back this way does not count on what was deleted.

**In "Can something be lost today"**, an archived project counts like any other: its rushes still need two machines, unless the workstations freed them. An erased one has no file any more.

## Notifications

The server writes what each workstation has to tell (`banc_server::news`), and may send it to Discord, Slack or ntfy too (`banc_server::webhook`). See [notifications](notifications.md).

## File cache

Off by default. With a quota, the server keeps the proxies and media of the workstations that cannot reach the depot, until the depot has them. What enters, and who reads it, is in [peer files](peer-files.md#the-cache-of-the-vps).

```toml
[cache]
quota_gb = 50      # 0 or no section: no cache
expire_days = 30   # without a request, for a file that no project shows any more
```

In Docker, `BANC_CACHE_QUOTA_GB` fills the quota.

**Room.** Two limits, both checked before a file is accepted: the quota, and the free space of the disk, of which 1 GiB stays free after everything expected, package uploads included. The place of a file is held from its first byte. When it does not fit, the least requested files that the depot has leave first. If that is not enough, nothing leaves, and the new file is refused: the workstation keeps it and says so.

**Who stays.** The files that a project shows stay, however old, as long as there is room. Those of an [archived project](projects.md#archiving-a-project) leave at the next look, and no new one enters. The others, old revisions and retired files, leave after `expire_days` without a request.

**Leaving.** A file leaves only after a depot proved, at that moment, that it holds it. The line of the catalog is only a reason to ask. A depot that is off, or late, proves nothing, and the file stays, even expired. The server looks every hour, and when room is needed.

**The quota taken away** while files are there: nothing enters any more, the files are still given, and they leave as the depot confirms them. The folder goes at the next start after the last one.

**What a crash leaves**, put right at the next start (`cache_repaired`):

| Cut | At the start |
|---|---|
| Place held, no byte received | The row goes. The workstation offers the file again |
| Middle of a reception | Kept, and resumed from the last checkpoint (64 MB at most are sent again). Dropped after 24 hours if nobody resumes it |
| File in place, row not marked complete | Marked complete |
| Depot asked, answer not used | The file is still there. The depot is asked again |
| Middle of a deletion, after the proof | The store no longer knows the file: its row and what is left of its content go |

The cache is not a depot. Its files are not in the [backup of the server](#backups-on-the-depot), nor read by the monthly check: a server restored elsewhere starts with an empty cache, and the workstations offer their files again. A copy that the depot found damaged proves nothing, so the file stays here for the repair.

Four files are received and eight sent at once. A file is never in memory, nor its outboard ([measurements](measurements.md)).

The first page of the web admin shows, under "Transferts et cache du serveur", the space used, the quota, the files that wait for the depot, and for each month what went direct, through the relay or from the cache, and what the server sent. `banc_server::traffic::by_project` gives the detail per project.

## Links to watch an export

An admin shares an export of a project with someone who has no Banc: a link opens a page of this server, which plays the file in the browser (`banc_server::review`, `ui/src/review`). It is the one place where someone from outside of the team reaches the server. The video goes [straight from the NAS to the browser](#the-video-straight-from-the-nas) when the two networks allow it, and through the VPS otherwise.

**The link** is `https://<server>/review/#<token>`. The token has 256 random bits and is in the fragment, so no log and no referrer holds it. The database only keeps its hash, so the address is shown once: "Nouvelle adresse" replaces a lost one, and closes the old one. A link ends after 30 days unless told otherwise (1 to 365), and can be cut at once: the videos being watched stop within one part. An unknown, ended or cut link gives the same answer, `review_gone`. With a password, the check goes through [the same delays](#slower-after-failures), counted per link and per address.

**What a viewer has** is a cookie for this link, sealed by the server, valid 12 hours and sent only to `/api/v1/review/<view>`. It opens nothing else. The page shows the title that the admin typed, the size, the rate and the time codes: never a path, a project, a machine or a person. The team opens the same page with its admin session.

**Versions.** A link leads to files by their content. A new export can be added to a link (20 at most): the address stays, and the earlier versions remain visible. The content of an export never changes, since a new file with the same name gets a derived one.

**What is accepted** is read in the file itself, on the depot (`review::movie`): MP4 or MOV, H.264 or HEVC, at a fixed rate. Nothing is converted. ProRes, DNxHR and the others are refused in words when the link is made. HEVC, 10-bit H.264 and a sound other than AAC get a warning there, and the page says so in a browser that cannot play them. The server keeps the rate as a fraction, the number of frames and the start time code, so a place is always a frame.

**Comments.** Whoever has the link can comment on a picture, after typing a name once, and answer. The team answers and marks a comment as done with its admin session: the page then shows "L'équipe" and no name. A comment belongs to a version and to a frame of it. A viewer can remove what they wrote in the same session, as long as nobody answered; the team removes any. The list of the links says what is new, and the team is [told once](notifications.md) when a viewer is done writing. The team still reads the comments of a link that ended.

**In Resolve.** A workstation asks for the commented exports of a project, then for the comments of one, over its authenticated connection (`Request::Reviews`, `Request::ReviewComments`, `review::shared`). It gets text, strokes and frames, never the token of a link, and it changes nothing here. An archived project answers too. See [the comments in the timeline](projects.md#comments-of-an-export-in-the-timeline).

What strangers send is text, shown as text: 2,000 characters, a name of 60, no control character and none that turns the reading direction. A link takes 500 comments. In a minute: 15 per address (or per session when a proxy hides the address), 60 per link, 600 for the server.

**Drawings** are kept as strokes (`banc_proto::review`), never as SVG, HTML or a picture: a tool among three, a color among four, and points from 0 to 10,000 across and down the picture. 40 strokes and 2,000 points per drawing, and 2 MiB of drawings per link. Anything else is refused.

**Streaming by the server.** The browser asks for ranges of bytes. The server asks the depot for parts of 512 KiB, checks every 16 KiB group against the BLAKE3 hash as it arrives, and passes them on. Nothing touches the disk of the VPS, and [the cache](#file-cache) is not involved. The index of a `mov` is often at the end of the file: the browser then jumps there first, which costs one more request.

| Bound | Value |
|---|---|
| Read ahead per video | 4 parts, 2 MiB |
| Videos at once | 24, of which 12 per link and 3 per viewer (a fourth closes the oldest) |
| Connections to one depot | 3 |
| Viewer who takes nothing, a pause for instance | Closed after 45 seconds. The browser asks again when it goes on |
| Depot that does not answer | 10 seconds, 3 tries per part |

The depot learns nothing new. It gives the server a content as it gives one to a workstation, and `catalog::server_may_ask` only allows it while the server has a cache or a link. Depots of earlier versions work. A depot that is off gives `depot_offline`: the page says so and tries again by itself.

**The page** has its own strict policy: no script, picture or request from elsewhere, no referrer, no frame, `noindex`. It bundles only the texts needed to watch and comment.

**With the rest.** The links and their comments are in the [backup](#backups-on-the-depot). Those of a project go when [it is erased](#archived-and-erased-projects), and an archived project takes no new one. A retired export stays visible through its link until the link is cut.

### The video straight from the NAS

The video starts through the server. Meanwhile the page and the depot look for a direct way, with WebRTC. When they find one, the video goes on over it, between two bytes and without a cut. What the server has begun, it first goes on with for two seconds of the video, so that the first picture never waits for the change. When it fails, the server takes over the same way. The person who watches sees no difference and has nothing to press.

| Step | Who |
|---|---|
| 1 | The page asks an outside service for its public address (STUN), and gives it to the server with the fingerprint of the certificate it has just made: `POST /api/v1/review/<view>/direct`. |
| 2 | The server checks the session and the link, then calls the depot over iroh (`banc/viewer/1`) with the content, by its hash. The depot asks for its own public address, and answers with its side. |
| 3 | The browser and the depot send to each other at the same moment. No port is open, as [between two workstations](#direct-links-with-no-open-port). |
| 4 | The page asks the depot for ranges of the file, and checks what it gets. A service worker (`/review/worker.js`) gives the bytes to the `<video>` element, which believes it reads from the server. |

**The right bytes.** WebRTC encrypts the link, and the fingerprint that the server passes on proves who is at the other end. It does not prove that the file is right. So the page checks each 16 KiB against the BLAKE3 hash that the server gave it (`ui/src/lib/bao.ts`), as a workstation does, before the video element gets it. One wrong group and this page never asks the depot again. The hash comes from the server over HTTPS, as does the page: whoever watches already trusts it for that.

**Who can watch.** The depot takes such a call from the server of its team only, by its iroh key, and only if it is a depot. It gives the one content that the call names: the browser asks for places in it, and has no word for another file. Cutting the link closes its direct views at once. The server also checks every 10 seconds that the link has not ended and that the session is valid, and says so to the depot: one that hears nothing for 30 seconds stops by itself. A compromised server gains nothing: it can already ask the depot for a content by its hash. The call holds data only, and there is nothing in it to run.

**Who sees what.**

| | Sees | Does not see |
|---|---|---|
| The viewer | The public address of the network of the NAS. In that same network, or behind the same shared address of a provider, also the private address of the NAS | A path, a project, a machine, a person |
| The NAS | The public address of the viewer | The name they typed, their comments |
| The outside service | The public address and a port of the browser and of the NAS, and the time. It may also learn from the browser that a page asked | The video, the link, the address of the server, who watches what |

The first line is inherent to a direct link. An admin can turn it off for all the links, in **Liens**: the videos then go through the server again, those being watched too, at once. It is on by default.

**The outside service** is `stun.cloudflare.com` and `stun.nextcloud.com`. The services of [the links between machines](#direct-links-with-no-open-port) speak another language, which browsers do not know. They tell an address and never carry the video: Banc uses no TURN server.

| `BANC_ADDRESS_DISCOVERY` | `BANC_REVIEW_DISCOVERY` | For the videos |
|---|---|---|
| empty | empty | The two above |
| `off` | anything | None: always through the server |
| anything | `off` | None: always through the server |
| names of your own | empty | None. Your services were chosen for a reason, and Banc asks no other |
| not `off` | names | These names, up to four, port 3478 unless told otherwise |

**Bounds.** A viewer must not hold back the rushes nor the backup.

| Bound | Value |
|---|---|
| Direct views | 1 per viewer, 6 per link, 24 for the server, 8 per depot. The next one goes through the server |
| Speed of a view | 4 times the rate of the video, from 4 to 25 MiB/s |
| Speed of a depot | 25 MiB/s for all its views |
| Sent and not yet received | 512 KiB per view |
| Browser that asks for nothing | Closed after 10 minutes. The page looks for the direct way again when it needs bytes |
| Looking for the way | 20 seconds, then again after 5, 30 and 120 seconds, and only while bytes are needed |

Without a viewer, nothing of it runs: no thread, no socket. The code is only in the image of the depot (the `viewers` feature of `banc-agent`), not in the program of a workstation.

**When it stays on the server**, nothing is said to the viewer, and the list of links shows "par le serveur":

- one of the two networks stops UDP, or its router gives a new port to each destination, as many phone networks and companies do;
- the direct way gives less than the video needs, and the server does better;
- the depot, the server or the browser is of before this version, or has no service worker (a private window of Firefox, for example);
- a network with IPv6 only: the direct way uses IPv4.

If the video fails to start through the service worker, the page puts it aside and plays from the server as before. The worker keeps nothing: no cache, and it only answers for the video of this page.

**What a viewer could do with it.** Give a false address, to which the NAS sends a few small packets for 20 seconds at most. It must be a public address, with a port above 1023. No video leaves before the browser at that address has proved, by its certificate, that it is the one that asked.

`dev/direct-video.sh` plays an export in real browsers between simulated routers, with the real server and the real agents. The [figures](measurements.md#lot-820-the-video-of-a-link-straight-from-the-nas-2026-12-26) are for both ways.

## HTTP API

Errors are JSON, `{"error": "<code>", "message": "<English text>"}`. The web admin maps codes to localized text (`error.<code>` in each catalogue).

| Method and path | Session | Purpose |
|---|---|---|
| `GET /api/v1/info` | no | Version, server iroh id, relay URL, direct addresses, `setup_required` |
| `POST /api/v1/enroll` | no | Enrollment (`banc_proto::enroll`) |
| `POST /api/v1/admin/setup` | no | First admin, with the `setup-token` file |
| `POST /api/v1/admin/login` | no | Opens a 12-hour session (cookie `banc_session`, `HttpOnly`, `SameSite=Strict`). `code` goes with the name and password once the answer is `code_required` |
| `GET /api/v1/admin/totp` | yes | Whether the second factor is on, and how many recovery codes are left |
| `POST /api/v1/admin/totp/start` | yes | Asks for the password. Answers the secret and the `otpauth://` link, once |
| `POST /api/v1/admin/totp/enable` | yes | Asks for a first code. Answers the recovery codes, once |
| `POST /api/v1/admin/totp/disable`, `.../recovery-codes` | yes | Ask for the password and a code. Turn it off, or replace the recovery codes |
| `POST /api/v1/admin/password` | yes | Changes the password: the current one, the new one, and a code when the second factor is on |
| `POST /api/v1/admin/logout` | yes | Ends the session |
| `GET /api/v1/admin/me` | yes | Current admin |
| `GET /api/v1/admin/server` | yes | The build that answers: version, commit and its date. The last two are `null` for a build made by hand |
| `GET /api/v1/admin/cache` | yes | Space, quota and files of the cache, bytes received this month by each way, and what the server sent |
| `GET /api/v1/admin/safety?after=` | yes | Copies per project, files that are not safe, 50 at a time and worst first (`next` gives `after`), disks of the machines. See [above](#can-something-be-lost-today) |
| `GET /api/v1/admin/depots` | yes | The depots: connected, last seen, disk. See [what a depot holds](#what-a-depot-holds) |
| `GET /api/v1/admin/depots/{id}/space` | yes | What takes the space, per project and per class, and what is expected but absent. `depot_unknown` |
| `GET /api/v1/admin/depot-updates` | yes | Server target version, running versions, availability and ten most recent requests per depot |
| `POST /api/v1/admin/depot-updates` | yes | Queue the server version (`target`) for eligible depot IDs (`machines`). Each depot polls over its authenticated control connection |
| `GET /api/v1/admin/depots/{id}/files` | yes | A folder (`project`, `folder`, `versions`), or a list of files (`search`, `absent`), 200 lines at a time (`sort`, `desc`, `after`) |
| `GET /api/v1/admin/depots/{id}/file` | yes | A file (`project`, and `path` or `version`): state, who has it, last check |
| `GET /api/v1/admin/traffic` | yes | Bytes received each month by each way, and what the server sent |
| `GET`, `PUT`, `DELETE /api/v1/admin/webhook` | yes | Where the notifications also go, without the address; sets it, turns it off |
| `POST /api/v1/admin/webhook/test` | yes | Sends a test message to an address, kept or not yet |
| `GET /api/v1/admin/diagnostics` | yes | Latest 100 events. Optional `machine_id`, `level`, `component`, `before` (exclusive event ID). `export=true` downloads all matching events with a technical snapshot. |
| `POST /api/v1/admin/diagnostics` | yes | Report an uncaught web interface error with only `rejection` (boolean), `line` and `column` (unsigned integers). |
| `GET`, `PUT /api/v1/admin/admin-key` | yes | Team admin key and its fingerprint |
| `GET`, `POST /api/v1/admin/invites` | yes | List, create (answer contains the link and the key, once; `page_missing` when the page of the invitations does not answer) |
| `POST /api/v1/admin/machines/{id}/person` | yes | Change the role of the person of a workstation |
| `POST /api/v1/admin/invites/{id}/revoke` | yes | Cancel a pending invitation |
| `GET /api/v1/admin/machines` | yes | Machines, with `online`, the last inventory, and `older_resolve` while someone in the library has a newer Resolve |
| `POST /api/v1/admin/machines/{id}/revoke` | yes | Revoke a machine and cut its connection |
| `POST /api/v1/admin/packages/uploads` | yes | Starts or resumes sending a package file. See [large files](#large-files) |
| `PUT /api/v1/admin/packages/uploads/{id}?offset=&name=` | yes | One piece of it, 4 MiB from the web admin |
| `DELETE /api/v1/admin/packages/files/{blake3}` | yes | Delete a file from the server. `package_file_used` while the draft or the published manifest needs it |
| `GET`, `POST /api/v1/admin/templates` | yes | Project templates. `POST` replaces the one with the same name. |
| `DELETE /api/v1/admin/templates/{id}` | yes | Delete a template. The projects made from it keep their settings. |
| `PUT /api/v1/admin/projects/{id}/title` | yes | Change the name shown for a project. Its folder keeps the first one |
| `GET /api/v1/admin/projects/{id}/files` | yes | Its files, last changed first, 32 at a time (`search`, `retired`, `before`) |
| `GET /api/v1/admin/projects/{id}/history` | yes | The revisions of a file (`path`, `before`) |
| `GET /api/v1/admin/backups` | yes | Last good backup, alert, depots, keys that open the backups, dates of the monthly check, damaged files |
| `POST /api/v1/admin/backups` | yes | Makes a backup now and answers at once: follow `busy`. `admin_key_missing`, `no_depot`, `depot_offline` |
| `GET /api/v1/admin/switchover` | yes | The [change of version](#changing-the-version-of-resolve): step, what is missing, and each workstation |
| `POST /api/v1/admin/switchover` | yes | `{"action": "postpone", "to": <date>}`, `cancel`, `retry` or `confirm`. `switchover_date`, `switchover_moved` |
| `GET /api/v1/admin/projects/{id}/archive` | yes | What stands between the project and its archive |
| `POST /api/v1/admin/projects/{id}/archive` | yes | Archive it. `lost` and `without_version` say what the admin agreed to go without |
| `POST /api/v1/admin/projects/{id}/reopen` | yes | Bring it back |
| `GET /api/v1/admin/reviews?project=` | yes | [Links](#links-to-watch-an-export) of a project, with their versions and when each was last watched |
| `POST /api/v1/admin/reviews/look` | yes | What an export is, before a link is made: `review_prores`, `review_dnxhr`, `review_codec`, `review_variable_rate`, `review_unreadable`, `review_not_at_depot`, `depot_offline` |
| `POST /api/v1/admin/reviews` | yes | Creates a link. The answer contains the address, once |
| `GET /api/v1/admin/reviews/direct`, `POST` | yes | Whether videos may go [straight from the NAS](#the-video-straight-from-the-nas) (`allowed`), and whether the configuration lets them (`possible`) |
| `POST /api/v1/admin/reviews/{id}/versions`, `.../prolong`, `.../renew`, `.../cut` | yes | Adds a version, gives more days, changes the address, or cuts the link |
| `POST /api/v1/review/open` | link | The token, and the password if there is one. Answers the name of the view and sets its cookie. `review_gone`, `password_required`, `review_bad_password` |
| `GET /api/v1/review/{view}` | cookie of the link | Title and versions, and whether the depot answers |
| `GET /api/v1/review/{view}/video/{number}` | cookie of the link | The video, by ranges |
| `GET`, `POST /api/v1/review/{view}/comments` | cookie of the link | What is said, and one more: `version`, `frame`, `name`, `text`, `drawing`, or `parent` for an answer. `review_bad_name`, `review_bad_comment`, `review_comments_full`, `too_many_attempts` |
| `POST /api/v1/review/{view}/comments/{id}/done` | admin session | Marks a comment as done, or not |
| `POST /api/v1/review/{view}/comments/{id}/remove` | cookie of the link | Removes a comment and its answers |
| `POST /api/v1/erase/look` | admin key | The archived projects, or the exact list of what would be deleted of one |
| `POST /api/v1/erase/order` | admin key | Delete the content of an archived project, with a signed order |
| `POST /api/v1/admin/projects/{id}/forget-resolve` | yes | Forget the project of Resolve, once deleted there: the next opening creates another one |

Enrollment refusal codes: `invite_unknown`, `invite_used`, `invite_revoked`, `invite_expired`, `invite_obsolete` (admin key replaced), `machine_key_known`, `bad_signature`.

### Large files

An installer of Resolve weighs several GB. The web admin sends it in pieces, each in its own request, because a proxy may limit the length of a request: Traefik, in front of Coolify and Dokploy, cuts a body after 60 seconds by default. The Caddy of `compose.yaml` has no such limit. No proxy setting to change.

- **Space** is checked before the first piece: the file, plus 1 GiB left for the rest of the server. Otherwise the answer is `server_full`. A file is at most 64 GiB. Files of past versions stay until an admin deletes them.
- **Resume**: a piece that fails is sent again, from where the server says it is. Choosing the same file again after a reload of the page carries on too. A restart of the server deletes the unfinished files (`*.part`): the upload starts again.
- **Memory** does not depend on the size: pieces go to the disk as they arrive, and the hash is computed along the way. An unfinished upload is forgotten after 24 hours.
- **Workstations** fetch two installers of Resolve at the same time at most, in places of their own: the packages of the day never wait behind them. A download that was cut starts again from where it stopped (`from` in `Request::File`). An older server ignores that field and sends the whole file, which the agent accepts.

Every change (admin created, admin key set, invitation created or revoked, machine enrolled or revoked, role of a person changed, Resolve version changed) writes a row to the `events` table.

## First start

1. Start the server. Without `public_url` in its configuration, it learns its address at step 2, from the HTTPS request of the first admin. With no admin, it writes `data_dir/setup-token` (mode 0600) and logs the file path, never the token.
2. Open the web admin, enter the token, choose a name and a password (12 characters at least). The file is deleted.
3. Register the admin key from the Banc window ("Clé d'administration", see `docs/workstation.md`). Until then the web admin refuses to create invitations.

The full setup on the VPS is step 1 of `docs/phase1-checklist.md`. `packaging/server/smoke-test.sh` starts the same Compose setup locally and checks it, with and without PostgreSQL; PRs run it.

## Admin sign-in

### Second factor

Optional, per admin, in the web admin, under "Réglages" then "Connexion": one-time codes of RFC 6238 (SHA-1, 6 digits, 30 seconds). It is on only once the admin has typed a first code back. A code of the previous or the next step is accepted, for clocks that drift, and the last step used is stored, so a code never works twice. Ten recovery codes, each good for one sign-in, replace a lost telephone.

What this protects: someone who learns the password, through a leak elsewhere or over a shoulder, cannot sign in. What it does not: **the server has to read the secret to compute the codes, so the secret is in the database as it is.** Whoever reads the database or the container's volume can make valid codes, and so can whoever opens a [backup](#backups-on-the-depot), which takes the admin key. Encrypting it with a key kept next to it would change nothing. Passwords (argon2id), recovery codes and session cookies (BLAKE3 of random values) are stored hashed. The second factor does not protect the admin key either, which stays on the admin's workstation: a stolen session still cannot sign a manifest.

Registering the admin key from the Banc window signs in too, so it has a field for the code. A code used in the browser does not work there: wait for the next one.

A wrong password gets the same answer, `bad_credentials`, whether the account exists and whether it has a second factor. `code_required` and `bad_code` only come after the right password.

### Changing the password

In the web admin, under "Réglages" then "Connexion". It takes the current password and, when the second factor is on, a code: an open session is not enough. The new one has 12 characters at least and is not the current one. The second factor and its recovery codes stay. The server writes an `admin_password_changed` event, without the password.

The other sessions of this admin are closed, and the one that made the change stays. Their known browsers (below) are forgotten, except the one in use, which gets a new cookie. People change a password because someone else may have it, and a browser that signed in with it would keep a count of attempts of its own, out of the common delay. The cost is small: the admin's other browsers count as unknown ones until they sign in again.

### Slower after failures

Wrong passwords and wrong codes count alike (`banc_server::throttle`). The first four cost nothing, since anyone mistypes. The fifth starts a delay of 2 seconds, which doubles at each new failure, up to 15 minutes. During the delay the answer is `too_many_attempts` (429, with `Retry-After`), without checking the password. An hour without a failure forgets them. The counts live in memory, in a table of fixed size, and a restart clears them.

- **Per account name**, existing or not, and **per address** (per /64 in IPv6), for browsers the server does not know.
- **A browser that has already signed in** is recognized by the `banc_browser` cookie, which opens nothing by itself. It has its own count: someone who fails on purpose does not slow the admin down there. The last 20 browsers of each admin are kept, for 400 days.
- **The password printed by `--reset-password`** skips the delay as long as the second factor is off: its 120 random bits cannot be guessed. Under a constant attack, that is the way in from a new browser. A password that a person chose, in the web admin or with `--choose`, never skips it.

A password check takes 19 MiB and a processor for some tens of milliseconds. One runs at a time for strangers and one for known browsers, with 8 waiting at most in each line. Past that, the answer is `too_many_attempts` at once.

### Address behind a proxy

`X-Forwarded-For` is only read when the connection comes from an address of `http.trusted_proxies`, from the right, so that a client cannot invent its address. Without that setting, a server behind Coolify's proxy sees the proxy's internal address for everyone. It then has no count per address, because one attacker would slow the whole team down, and the count per account remains. A connection straight from a public address is always counted.

In Docker, `BANC_TRUSTED_PROXIES` fills the setting, separated by commas. `packaging/server/compose.yaml` sets it for its Caddy. On Coolify, `10.0.0.0/8,172.16.0.0/12` covers the usual Docker networks. Only do this if the HTTP port is reachable through the proxy alone.

## Forgotten admin password

`banc-server --config <file> --reset-password [--admin <name>]` gives an admin a new random password, turns off their second factor, closes their sessions, forgets their known browsers and writes an `admin_password_reset` event. It works next to a running server. In the Docker image, `banc-reset-password [name]` is the short form (`packaging/server/README.md`). What it prints says where to choose another password.

With `--choose` (`banc-reset-password --choose [name]`), it asks for the new password twice in the terminal instead (`banc_platform::terminal`), without showing it, and does the rest in the same way. There is no argument and no variable for the password, which would stay in the history of the shell and in the list of processes. Without a terminal, and on Windows, it refuses and changes nothing. The delay after failures still applies to a chosen password, 15 minutes at most.

Access to the container is the only proof asked for: it already gives access to the database. Nothing in the HTTP API leads to it.

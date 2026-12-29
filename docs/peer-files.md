# Peer files and the depot

The agent can publish and fetch individual files. An agent enrolled with the **depot** machine role automatically follows the team catalog. On a NAS it runs in Docker: see [the depot on a NAS](../packaging/depot/README.md). This works independently of Resolve.

## Using it

Upgrade the [server and agents](diagnostics.md#rollout). Enroll the participating agents with invitations for the same team. Choose the depot machine role when creating its invitation. Each agent needs a live server connection. Check it with `banc-agent status`.

On the source workstation run the following as the editor.

```sh
banc-agent publish "/path/to/clip.mov"
```

The command prints the 64 lowercase hex digits of the BLAKE3 hash after the server acknowledges the announcement. Copy that value to the receiving workstation and choose a new destination name in an existing directory.

```sh
banc-agent fetch <hash> "/path/to/new-clip.mov"
```

Replace `<hash>` with the printed value. Both commands accept `--socket <path>` for a non-default agent endpoint. A destination that already exists is left intact. The destination filesystem must support hard links.

**Access is team-wide.** Only publish material intended for the whole team. Any active enrolled machine that knows the hash can request the file. Local users with access to the agent socket can publish and fetch as that machine. There are no per-project permissions yet. [Projects](projects.md) use the same transfers and add paths and revisions. Revocation prevents further network access. It cannot erase copies already received.

## Storage and recovery

- For `publish` and `fetch`, the CLI opens paths as the current user. The system service receives only a hash, size and verified bytes. It stores a private copy under its state directory in `identities/<machine-key>/store`. A new enrollment gets a separate store.
- The files of a [project](projects.md) are held in place instead, see below. The depot keeps its own copy of everything.
- Allow space for a full copy of each file given to `publish` or `fetch`, plus temporary data and verification metadata. A [retired file](projects.md#retired-files) stays in the depot. There is no automatic eviction, disk quota or unpublish command. A person can [free the space](projects.md#freeing-space) of project files. Each file is limited to 16 TiB. The depot needs room for the whole catalog.
- The VPS stores content hashes, sizes and reported locations. A source must be online and must check the requesting machine and hash with the VPS before sending. Direct addresses are kept for the session. See [several sources](#several-sources) for the order. The VPS can also keep proxies and media until the depot has them, see [the cache](#the-cache-of-the-vps).
- Transfer uses `banc/blobs/1` and verified 16 KiB groups. Checkpoints keep verified ranges on the agent so a retry can continue from other sources. Rerun a failed command with the same hash or unchanged source. User-facing output appears only after verification. A source detecting corruption invalidates its record and attempts to withdraw its announcement.
- The depot checks missing hashes on connection and on catalog notices, and retries unfinished work after five minutes. It skips workstation package installation. Use [Diagnostics](diagnostics.md) to check transfers and reported copies. A successful publish confirms a catalog entry. It does **not** confirm another copy. Counts include offline machines and can become stale. Keep the originals and a separate backup. For the files of a card, the workstation [asks the depot for a proof](ingest.md#two-verified-copies).

## Monthly check of the depot

`banc_agent::files::check` reads every file of the depot again, 30 days after the last time, and compares it with its hash (`banc_blobs::check`). A file just received was verified, so its month starts then.

- **Slow on purpose.** Pieces of 16 MiB, each followed by a rest three times as long as the read: a quarter of the disk's time at most. It waits for the transfers to end, for a minute at most per piece, so that a depot that is never idle is checked too.
- **It resumes.** The record of each file keeps its date and how far the check is. A restart goes on in the middle of the file.
- **At rest, nothing.** The depot looks once a day which files are due. Workstations do not check anything.
- **A damaged file** is marked in its record before anything else. From then on the store does not serve it, does not count it and gives no proof for it, even after a restart. If only the hashes next to the file were damaged, the depot writes them again. Otherwise it withdraws the file from the catalog, tells the server (`damaged_copies`), and fetches it like any other it lacks. The damaged data stays until a good copy replaces it: nobody may have another.
- **Dates.** The server keeps `checked_at` for each copy of a depot. The page "Sauvegardes" shows the oldest, how many files have none yet (those received before this feature, until their first check), and the damaged files.

**Limit.** A [proof](ingest.md#two-verified-copies) reads the last 16 KiB of a file, not all of it. Damage elsewhere in the file is unknown until the next check, or until someone fetches it.

**An archived project** is checked like the others: its files are the ones nobody opens, so nobody else would notice.

## Erasing on the depot

Apart from the replacement of a damaged file, `banc_agent::files::erase` is the only code of a depot that deletes a file of the team. It follows from an [order signed by the admin key](server.md#archived-and-erased-projects), never from the word of the server.

1. The server says that there is something to erase, at the connection or later. It is a notice without content.
2. The depot asks for the order and its list. It checks the signature against the admin key it recorded when it joined the team, and the list against the digest of the order. Until both are right, nothing is touched.
3. It writes the order down, then asks the server, 512 files at a time, which ones may go. The server withdraws the depot from its catalog in the transaction that checks that no project uses them now.
4. It deletes them, and writes down that the order is done.

| What happens | What the depot does |
|---|---|
| It was off | It asks at its next connection. The web admin names it meanwhile |
| The content entered another project since | The server takes it out of the answer: it stays |
| A list that is not the signed one, another key | Nothing is deleted, `erasure_refused` in the journal, once |
| Cut in the middle | The order is on its disk: it goes on at the next start |
| A file is being sent or checked | It tries again after 10 seconds |
| A server restored from an older backup | The depot tells it the orders it carried out, with their signatures |
| An agent that does not know erasing | It never asks. The web admin shows it as late, and nothing is deleted there until it is updated |

**What a lying server can do.** Hold an order back, for ever, or say that a file has to stay. Bring an order back later: it can only delete, on a depot, what the admin agreed to delete once. It cannot add a file, nor make an order. It could lie before the signature, by putting the files of another project in the list. So the window compares the list with the projects that this workstation synchronizes, and signs nothing if one of them uses a file of the list. A project that is not on the admin's workstation is not covered: this is the limit.

An order has no expiry on the depot, because a depot may stay off for months. The workstations delete nothing, and neither does the depot's copy of the [backups of the server](server.md#backups-on-the-depot): the contents are not in them.

## Several sources

`banc_blobs::shares` decides who gives what, as pure rules. `banc_agent::files::sources` connects to the machines.

**Order.** The path that iroh reports decides, not a guess, and it is read again twice a second:

1. The same local network. The remote address is private (RFC 1918, link-local, IPv6 `fc00::/7`), or it is in the same IPv6 `/64` as the local address of the path. A company VPN with private addresses therefore counts as local.
2. Another direct path. These machines join only when no local one is there, or when the local ones give less than 1 MiB/s together.
3. The [cache of the VPS](#the-cache-of-the-vps), when it has the file, and only while no direct source gives anything. A source that answers `Busy` gives nothing for now.
4. The relay, one machine at a time, and only when neither a direct one nor the cache works. While a file comes through it, the agent looks for a direct path every 30 seconds, asks the server again who has the file, and stops the relayed transfer as soon as it finds one.

**Machines in two homes** start through the relay, and get a [direct path](server.md#direct-links-with-no-open-port) within a second when their routers allow it.

**Ranges.** A file under 16 MiB comes from one source at a time. A larger one comes from up to 4.

- The first source is asked everything that is missing, in one request. A file with a single source costs what it did before.
- A source with nothing to do takes the end of the range that would finish last, in proportion to the two speeds, on a group of 16 KiB. The first one is stopped when it reaches the cut.
- A source silent for 2 seconds loses its whole range to the next one free. So does one that is late on the last 2 MiB.
- A group leaves the table right before it is written. It belongs to one source at a time, and what still arrives from the previous one is dropped.
- A source that fails gives its range back. It is called again only if it had given something. One that sends wrong data is reported (`hash_mismatch`) and not asked again for this file until the agent restarts.

All of them write to the same partial file, so the memory does not depend on the size, and a stop resumes as before. The protocol did not change: older agents work on both sides.

**A browser** is not a machine of the team, and never a source. The depot sends it an export in [another way](server.md#the-video-straight-from-the-nas), at 25 MiB/s at most for all of them.

## Upload limit

What a workstation sends outside its local network is held to half of what its line can send, for the whole machine and not for each receiver, relayed or not. There is no limit on the local network. A depot has none: nobody works on it, and it serves the team.

The agent also tells the window how fast the depots alone take files, over the last 5 seconds (`AgentStatus::to_depot`).

There is no speed test. The files being sent are the measure (`banc_agent::files::uplink`):

- An upload starts without a limit. After one second, the agent counts for 3 seconds what really leaves on its connections. Half of it becomes the limit.
- It measures again after 5 minutes, during the next transfer: a laptop changes networks. This means about 4 seconds at full speed every 5 minutes of sending.
- A receiver slower than the line gives too low a figure, until the next measure. The limit is never under 256 KiB/s, so a transfer always ends.
- Nothing runs when nothing is sent.

Not there yet: the setting for the admin.

## Who goes first

On a shoot, the line of one laptop carries everything. `uplink::place` gives each file that leaves the local network its place, as a pure rule:

1. a proxy or another light file, for the depot;
2. the same, for a workstation;
3. a rush, for the depot;
4. a rush, for a workstation.

On a workstation, each place gets what those ahead of it leave of the pace, by what they really took during the last second. A slow receiver ahead holds nobody back, and a fast one leaves 16 KiB a second to each file that waits. None stops: a receiver takes a silent source for a dead one. The pace may be passed for one second, when someone ahead speeds up. While the line is measured, 4 seconds at the start and then every 5 minutes, all send freely: only a full line tells its speed. A depot has no pace, so it holds nobody back either. A line that is free serves whoever asks, so a proxy never waits for a depot that wants nothing. The other workstations then take the rushes from the depot: a receiver with fewer than 4 sources for a large file asks the server again every 30 seconds who has it.

- The receiver says its place in its request (`transfer::Turn`). An older one says nothing, and goes last. An older sender does not read it, and sends as before.
- **The depot** fetches along two lanes, each with its own places: the light files (`Request::Missing { light }`), and everything. A new proxy starts at once, however many rushes wait. The server knows a proxy by its path, so it calls the depot again when a file gets its place in a project. An older server does not answer for the light lane, which then rests.
- **A synchronization** sends the light files before the rushes, and receives them the same way. While it receives rushes, it hears of new light files and takes them before the next rush.

## Pause during a render

While Resolve renders, a workstation sends no file, not even on the local network: the disk and the processor are for the render.

- **Refused, not held.** A request gets the answer `busy`, and an upload under way is cut. The receiver keeps what it verified and turns to another source. An older receiver takes the answer for a network failure, and tries elsewhere too.
- **Still answered**: the proofs that a file is there, and files of a single group (16 KiB). Freeing space and "two copies" stay right.
- **No other source**: the file waits. The window says that the workstation renders, the source is not suspected, and the next automatic synchronization tries again, within 5 minutes while Resolve is open. A rush or an export fetched by hand has to be asked for again.
- **It ends by itself.** The session helper says `busy` through the local endpoint after each observation, for 3 minutes. The service accepts no longer time, so a helper that dies cannot silence a workstation. If Resolve stops answering, the pause goes on, for an hour at most. Any local user can say `busy`, and nothing else.
- **Never on a depot.**
- A render in any library pauses the uploads: Resolve does not say which one is open while it renders. Banc then only learns that something renders.

## Files held in place

The service serves the files of the Banc volume from where they are. It keeps only their verification metadata, about 0.4% of their size, and a record with their path in the volume, their size and their date.

The service runs as the system, and every local user can write to the volume. So the user process names a project, a path inside it, and the hash of the content. The service then:

1. Accepts only a project name and a path that `valid_path` allows. Never an absolute path, `..`, a hidden file or a Windows stream.
2. Walks from the volume one folder at a time, each opened from the previous one, and never through a symbolic link or a junction (`banc_platform::volume::open_file`). The volume itself may be a link, set up by the administrator.
3. Refuses anything but a regular file with a single name. A second hard link could be a file its author cannot read.
4. Reads the whole file and compares its hash with the one given. Someone who cannot read a file cannot have it shared.
5. Announces it to the team, checks that the file did not change meanwhile, records it, and only then drops the private copy it may have.

Steps 1 to 3 are done again each time the file is served. A file whose size or date changed is not served, and each group of 16 KiB is checked before it leaves. The service then withdraws its announcement, and the next synchronization checks the file again and reports it. A volume that is not there withdraws nothing, even with an empty folder in its place.

**Freeing a file** ([rules](projects.md#freeing-space)). The user process deletes the file, never the service. Before that, the service asks a depot to prove that it holds the content. For a rush it also asks another machine, not to allow the deletion, but to know whether the depot is left alone with it. It then puts its record aside, so that it no longer serves the file, and asks the server to withdraw this machine. A refusal puts the record back. An agreement drops the verification metadata and the private copy with the same hash. If the answer is lost, the record stays off and the next synchronization registers the file again. Private copies of other contents, such as a replaced revision, are not touched. A deletion agreed this way is reported as `file_released`.

A file the service refuses is still shared, through a private copy, as with `publish`. This covers files with another hard link, and a synchronization with `--volume` on another folder than the Banc volume.

## The cache of the VPS

Off until the admin gives it a [quota](server.md#file-cache). Without one, the server does not speak its protocols and workstations send nothing.

It covers one case: a workstation has what the others need, the depot cannot take it, and the workstation is about to be turned off. It is a passage, never a copy. The server gives it apart from the machines that hold a file (`Reply::Sources::cached`), so nothing that counts copies or asks for proofs can take it for one: neither [freeing space](projects.md#freeing-space) nor [formatting a card](ingest.md#two-verified-copies).

**What enters.** The workstation asks which of its files the server wants, and offers them one at a time on `banc/cache/1`. The server decides again on each offer, from its catalog alone, before a byte of the file arrives:

- the hash is in the catalog, with this size, and this machine announced it;
- every path of this content in every project is of class `proxy` or `media`, and one of them is in use. A content that is also a rush or an export is refused;
- no depot has it;
- it fits, see below.

**When.** After each synchronization, only if no depot answers this workstation on a direct path. With **Vérifier avant d'éteindre**, always, since the depot may be slow. Nothing leaves while Resolve renders, and the limit of the uploads applies.

**What does not.** The plan also caches a file on its way through the relay. Banc does not: the relay only sees encrypted traffic, so this would take a second sending of the same file. The case is covered from the other end, because a workstation that the depot cannot reach directly fills the cache after its synchronization, and the cache comes before the relay. A file that came through the relay before that costs the VPS once per receiver.

**Reading from it.** The cache speaks `banc/blobs/1`, like any source. The receiver checks each group of 16 KiB against the hash it asked for, and puts a cache that lies aside like any liar. The server checks each group against its outboard before it sends it: a file damaged on its disk is dropped, and the workstation offers it again. The depot catches up the same way, resumes after a cut, and then confirms.

**Traffic.** Each agent reports how many bytes it received directly and through the relay, per content, in batches of 64 at most twice a minute. The server counts what the cache sends itself. A report is held to the size of the content per entry, a content that no project uses counts for nothing, and the table keeps one line per project and month for 24 months. A content shared by several projects counts for the first one.

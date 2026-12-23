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
- The VPS stores content hashes, sizes and reported locations. A source must be online and must check the requesting machine and hash with the VPS before sending. Direct addresses are kept for the session. The agent tries direct connections first, then the team's relay if configured. The VPS has no media cache in this version.
- Transfer uses `banc/blobs/1` and verified 16 KiB groups. Checkpoints keep verified ranges on the agent so a retry can continue from another source. Rerun a failed command with the same hash or unchanged source. User-facing output appears only after verification. A source detecting corruption invalidates its record and attempts to withdraw its announcement.
- The depot checks missing hashes on connection and on catalog notices, and retries unfinished work after five minutes. It skips workstation package installation. Use [Diagnostics](diagnostics.md) to check transfers and reported copies. A successful publish confirms a catalog entry. It does **not** confirm another copy. Counts include offline machines and can become stale. Keep the originals and a separate backup. For the files of a card, the workstation [asks the depot for a proof](ingest.md#two-verified-copies).

## Files held in place

The service serves the files of the Banc volume from where they are. It keeps only their verification metadata, about 0.4% of their size, and a record with their path in the volume, their size and their date.

The service runs as the system, and every local user can write to the volume. So the user process names a project, a path inside it, and the hash of the content. The service then:

1. Accepts only a project name and a path that `valid_path` allows. Never an absolute path, `..`, a hidden file or a Windows stream.
2. Walks from the volume one folder at a time, each opened from the previous one, and never through a symbolic link or a junction (`banc_platform::volume::open_file`). The volume itself may be a link, set up by the administrator.
3. Refuses anything but a regular file with a single name. A second hard link could be a file its author cannot read.
4. Reads the whole file and compares its hash with the one given. Someone who cannot read a file cannot have it shared.
5. Announces it to the team, checks that the file did not change meanwhile, records it, and only then drops the private copy it may have.

Steps 1 to 3 are done again each time the file is served. A file whose size or date changed is not served, and each group of 16 KiB is checked before it leaves. The service then withdraws its announcement, and the next synchronization checks the file again and reports it. A volume that is not there withdraws nothing, even with an empty folder in its place.

**Freeing a file** ([rules](projects.md#freeing-space)). The user process deletes the file, never the service. Before that, the service asks the depot, and another machine for an original, to prove that they hold the content. It then puts its record aside, so that it no longer serves the file, and asks the server to withdraw this machine. A refusal puts the record back. An agreement drops the verification metadata and the private copy with the same hash. If the answer is lost, the record stays off and the next synchronization registers the file again. Private copies of other contents, such as a replaced revision, are not touched. A deletion agreed this way is reported as `file_released`.

A file the service refuses is still shared, through a private copy, as with `publish`. This covers files with another hard link, and a synchronization with `--volume` on another folder than the Banc volume.

Resolve integration, project permissions, concurrent ranges from several peers, and cache management remain future work.

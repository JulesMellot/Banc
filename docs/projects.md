# Shared projects

A project is a folder that has the same content on every workstation, at the same path. This is the file side of phase 3. Nothing here opens Resolve yet.

## Using it

In the window of a connected workstation: **Créer le projet**, then **Synchroniser**. The first synchronization creates the Banc volume and the folders `Rushes`, `Audio`, `Graphics`, `Media` and `Exports`. Put files in them and synchronize again. The web admin lists the projects and how many of their files the depot holds.

The same from a terminal, as the editor:

```sh
banc-agent project create "Film"
banc-agent project sync "Film"
banc-agent project sync --originals "Film"
banc-agent project list
```

`--volume <dir>` uses another folder than the Banc volume, for development. Each command prints JSON, one object per line, `progress` lines first for `sync`.

The server and the agents must all be updated. An older server does not answer project requests.

## What a synchronization does

The class follows from the path.

| Path | Class | Distribution | May change |
|---|---|---|---|
| `Rushes/**/Proxy/**` | proxy | automatic | no |
| `Rushes/**` | original | on request | no |
| `Exports/**` | export | on request | no |
| everything else | media | automatic | yes, with revisions |

- **New or modified here**: hashed, handed to the agent, then committed with the revision it started from. A file whose size and date did not change is not read again.
- **New elsewhere**: fetched, verified, and put in place in one step. A file that changed on the disk in the meantime is left alone.
- **Modified on both sides**: the first publication keeps the path. The second becomes `logo (Paul, 11-11).png`, and both workstations end up with both files. The date is in UTC.
- **A rush, proxy or export with another content**: reported, never shared. To get the published one back, move the file away and synchronize, with `--originals` for a rush.
- **Deleted here**: comes back at the next synchronization, except rushes and exports, which wait for a request. Nobody else loses the file.
- **Not shared**: hidden files, `Thumbs.db`, `desktop.ini`, symbolic links. Names that do not exist on the three systems (`what?.wav`, `nul.wav`) are reported.
- **Damaged on the disk**: a file whose content no longer matches its hash is not sent to anyone. The next synchronization reports it.
- **Unplugged disk**: a missing volume is an error, never an empty project.

`.banc/index.json` in the project keeps what this workstation knows. Deleting it only costs a new hash of every file.

## Versions

The server keeps numbered versions of a project: exported `.drp` files, to render, restore or archive it. No command and no window screen uses them yet. The messages are in `banc_proto::project`, the rules in `banc_server::versions`.

| Request | Answer |
|---|---|
| `publish_version`: project, hash, comment, and `base`, the version it started from when there is one | `published`, with the version and its number |
| `versions`: project, and `before` to read further back | `versions`, newest first, 16 at most |

- **No lock**: the server gives the next number. Two people who publish at the same time get two versions, and `base` shows that they started from the same one.
- **A version never changes.** To bring an old one back, publish its content again with the latest number as `base`: it becomes the newest.
- **A request sent again** after a lost answer gets the version it already made. The same machine, content, `base` and comment make the same request.
- The machine must have announced the content, like any project file, and the depot copies it. A comment has 500 characters at most.
- A `base` the server does not know, after a restored backup, is left out rather than refused.

An older server closes the stream of a request it does not know, without an answer, and keeps the connection.

## Space on the disk

A project takes its own size plus less than 1%: the service [holds the files in place](peer-files.md#files-held-in-place). A file being received takes twice its size until it is in place.

- **Copies made by an older version** go at the first synchronization, one by one, each after its project file was read again and verified. That synchronization reads the whole project once. A copy whose project file is damaged or missing stays.
- **A revision replaced by a newer one** is copied first when no connected depot holds it, so that the history stays complete. The copy stays until freeing space exists.
- **A file you overwrite yourself** has no second copy here. If neither the depot nor another workstation had fetched it, the previous content is gone.
- **A file with another hard link** costs a private copy.

## The Banc volume

| OS | What the service does |
|---|---|
| macOS | Adds the APFS volume `Banc` to the container of the internal disk, then turns ownership off so that an account without administrator rights can write. Mounts it if it exists but is unmounted. |
| Windows | Creates `Banc` on the fixed disk with the most free space and gives it the letter `B:`, at once and at every startup. |
| Linux | Creates `/Volumes/Banc`. A mount or a link made beforehand is used as is. |

Something else at that place is reported and left alone. The commands come from prototype P1. **The macOS and Windows code has only been compiled**, never run on a real machine.

## Limits

- A synchronization is started by hand. The automatic one, while Resolve is open, comes with the session helper.
- The Mapped Mount, without which a Mac project shows its clips offline on Windows, is set by Banc on macOS and Windows and by hand on Linux. See [Resolve's preferences](resolve-preferences.md).
- No choice of disk in the window, no freeing of space, no restoring of an old revision, no deletion or renaming of a project. Moving a file publishes it at the new path, and the old path comes back.
- Every member of the team sees every project.

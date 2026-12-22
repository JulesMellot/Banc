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
- **Unplugged disk**: a missing volume is an error, never an empty project.

`.banc/index.json` in the project keeps what this workstation knows. Deleting it only costs a new hash of every file.

## The Banc volume

| OS | What the service does |
|---|---|
| macOS | Adds the APFS volume `Banc` to the container of the internal disk, then turns ownership off so that an account without administrator rights can write. Mounts it if it exists but is unmounted. |
| Windows | Creates `Banc` on the fixed disk with the most free space and gives it the letter `B:`, at once and at every startup. |
| Linux | Creates `/Volumes/Banc`. A mount or a link made beforehand is used as is. |

Something else at that place is reported and left alone. The commands come from prototype P1. **The macOS and Windows code has only been compiled**, never run on a real machine.

## Limits

- A synchronization is started by hand. The automatic one, while Resolve is open, comes with the session helper.
- The Mapped Mount is not written yet: a Mac project shows its clips offline on Windows until it is set by hand.
- The agent keeps its own verified copy of every file, so a project takes twice its size on a workstation.
- No choice of disk in the window, no freeing of space, no restoring of an old revision, no deletion or renaming of a project. Moving a file publishes it at the new path, and the old path comes back.
- Every member of the team sees every project.

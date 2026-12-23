# Adding rushes

Copies a camera card, a disk or a folder into a project, checks the copy, and says when the card can be formatted. Section 6 of the plan, "Adding rushes". Proxies and the import into Resolve come later (lot 4.8).

## Using it

In the window, under the project: **Ajouter des rushes**, then the folder, the shoot day and the camera, then **Copier et vérifier**. The files go to `Rushes/D03/CamA/`, with the folders of the card. The window can be closed, the copy goes on. Leave the card plugged in until the window says "Deux copies vérifiées, vous pouvez formater la carte".

The same from a terminal, as the editor. Each command prints JSON, one object per line.

```sh
banc-agent ingest --day 3 --camera A "Film" /Volumes/A001
banc-agent ingest --check "Film"
```

The camera is 1 to 8 letters or digits, written in capitals. **Many cameras give the same names to each card** (`C0001.MP4`, `MEDIAPRO.XML`). A second card for the same day and camera is then refused, and nothing is replaced. The window offers the next free camera name in one click: A, then `A2`, `A3`. This needs a file of the same name and another size: if every size is the same, the copy stops at the first file that differs instead, and the name is to be typed.

## Before anything is copied

The copy does not start if one of these is found. The first four are listed with their files.

- a name that one of the three systems refuses, or a path too long once in the project;
- two names that differ only by their case;
- a file of the project, here or on another workstation, with the same name and another size;
- the same name in another case;
- a source inside the Banc volume, or that contains it;
- not enough space: what is left to copy, 1% and 256 MB;
- another copy running in this project.

What macOS and Windows leave on a card (`.DS_Store`, `._*`, `.Trashes`, `System Volume Information`...) is ignored. **Other hidden files and links are not copied, and the window names them**, also next to the message that allows formatting. Empty folders are not copied.

## The copy

The program runs as the user (`banc_agent::project::ingest`), never in the service. For each file:

1. It is read from the card, hashed, and written to `.banc/ingest/tmp/`. The synchronization never looks there.
2. The copy is flushed to the disk, then read back and hashed. Another hash stops everything.
3. It gets its name in one step, which fails if the name is taken. So a file under its final name is whole and verified, and a synchronization can publish it at once.

A file already there is compared by content with the one of the card: the same is kept, another one stops the copy. At the end, the card is listed again: a file added or changed meanwhile stops the copy too.

**The card is only read.** Banc opens its files for reading and writes, renames or deletes nothing on it. The system itself may note the date of the last access or add its own files, as with any card that is plugged in.

**After an interruption**, "Reprendre la copie" does the same work again. The card is read whole once more, and so are the files already copied: one may have been damaged since, under the same date. They are not written again. A file cut in the middle starts from its beginning.

The program reads 1 MB at a time, whatever the size of the files. See [the measurements](measurements.md#copying-a-card).

### What the read-back proves

It proves that the bytes the system gives back are those of the card. Banc asks the system to write the file to the disk first, and to read it from there rather than from its memory:

| OS | How |
|---|---|
| Linux | `fsync`, then the pages in memory are dropped (`POSIX_FADV_DONTNEED`) |
| macOS | `F_FULLFSYNC`, and `F_NOCACHE` on both files |
| Windows | `FlushFileBuffers`, then a read with `FILE_FLAG_NO_BUFFERING` |

These are requests: a system may ignore them, some disks and network volumes do. **The disk may also answer from its own memory.** So the read-back finds a bad cable, a bad memory or a program error. It does not prove that each cell of the disk will keep its content. The second copy is there for that. The macOS and Windows variants have only been compiled, never run on a real machine.

The service reads the file from the disk a second time before announcing it to the team, and the depot checks each group of 16 KiB that it receives.

## "Two verified copies"

The state of a card is worked out again at each look, and never stored. The message appears only if all of this is true:

1. every file of the card was copied and verified, and the card did not change meanwhile;
2. each copy here still has the size and the date it had when it was verified, or was [freed on purpose](projects.md#freeing-space) with that same content;
3. each file is published in the project at its place, with the content that was read from the card;
4. **the depot proved that it holds that content.** What the server believes is not enough: a depot may have lost a file since. The workstation asks the depot itself, over the transfer protocol, for the last 16 KiB of the file. They arrive with the hashes that tie them to the hash and size of the whole file.

A depot that is off proves nothing, and the card waits. The window asks again every 10 seconds while a card waits; nothing runs when it is closed.

**A look asks the depot for 5 seconds at most**, for all the cards shown, then answers with what is known. The proofs are written down, so the next look goes on from there. The files are asked by pages, one of each card in turn: a card that the depot does not have yet is left after 16 misses in a row and does not hold up the others. All the files of a page go through one connection, 16 at a time ([measurements](measurements.md#asking-the-depot)).

A depot that has lost a file notices when it is asked, and fetches it again from the workstation.

What it does not prove:

- The depot checked the whole file when it received it. When asked, it checks the size, the date and the last 16 KiB, not the whole file on its disk. The monthly check is lot 7.1.
- A proof is kept with its date, which the window shows. The depot is not asked again about that file.
- An empty file has nothing to prove: the announcement of the depot counts.
- A copy damaged here later, under the same size and date, is only found when the file is read again.

## The report

One file per copy in `.banc/ingest/`, never published and never deleted. One JSON object per line: what was asked, each file with its hash, size and date, the end or the reason of the stop, then the proofs of the depot. A line that is cut or damaged makes the card incomplete, never safe. The window shows the last five cards of a project. A copy that was cut is no longer shown once a later one, from the same source to the same folder, is complete and has all its files.

The synchronization takes the hashes of these reports for the files whose size and date did not change. It saves one read, and a copy damaged since is not published in the place of the good one.

## Limits

- The server must answer when the copy starts, to know the project.
- No button to stop a copy. Unplugging the card stops it, and nothing is lost.
- Nothing tells that a card is safe while the window is closed (lot 6.4).
- A rush moved on purpose shows as changed.

# Adding rushes

Copies a camera card, a disk or a folder into a project, checks the copy, and says when the card can be formatted. Several folders and files at once are [sorted first](#dropping-anything). Then, on a click, imports it into Resolve and makes the proxies. Section 6 of the plan, "Adding rushes" and "Proxies".

## Using it

In the window, under **Médias** in the project: **Copier une carte**, then the card. [Banc works out the rest](#one-click) and says where the card went. Each card has its own folder, `01_RUSHES/D03/CAM_A/CARD_01/`, then `CARD_02`, with the folders of the card in it. Resolve is not needed on that computer. The window can be closed, the copy goes on. Leave the card plugged in until the window says "Vous pouvez la formater" beside the card.

The same from a terminal, as the editor. Each command prints JSON, one object per line.

```sh
banc-agent ingest "Film" /Volumes/A001                            # day and camera worked out
banc-agent ingest --plan --day 3 --camera A "Film" /Volumes/A001   # the folder it would go to
banc-agent ingest --day 3 --camera A "Film" /Volumes/A001
banc-agent ingest --day 3 --camera A --rushes-later "Film" /Volumes/A001   # only the proxies leave
banc-agent ingest --send-rushes "Film"                                     # then the rushes
banc-agent ingest --move --day 2 --camera B "Film" 01_RUSHES/D03/CAM_A/CARD_01   # before it leaves
banc-agent ingest --check "Film"
```

The camera is 1 to 8 letters or digits, written in capitals.

### One click

`banc_agent::project::shoot::decide` is pure, and reads what [the sorting](#the-sorting) and [the cameras](cameras.md) found in the folder. It has three answers:

- **Copy.** The folder is one card, and its day and its camera are known. A value that is only worth checking is no reason to ask: the window says where the card went.
- **Ask**, once, and only for what cannot be known: the day, the camera, or whether a folder of an unknown camera is a card at all.
  - *The camera* is known when a name or a folder tells it (Blackmagic, ARRI, RED, GoPro...), or when no camera was used in the project yet. Otherwise it is asked, even with a single camera of that family so far: two cameras of one model both write `C0001.MP4`, and the first clips leave before anyone could correct a wrong folder. The last camera of the family is filled in, so the same camera again is one click.
  - *A card already copied from this workstation*, with the same list of files, keeps the day and the camera it has, and nothing is asked.
- **Choose.** There is more than one card in it, as in a whole disk or a home folder. Nothing is copied, and the folder goes to [the plan](#dropping-anything).

**Changing the place** (`ingest::move_to`): another day or camera, as long as the team has nothing of the card. Files leave [as soon as they are verified](#each-clip-leaves-at-once), so on a good connection this lasts a few seconds. It is for a computer with no connection, or that cannot reach the server. Once a file is published, its path is in the team's projects and Banc does not change it.

### On the workstation of a camera assistant

With [this role](server.md#the-role-of-a-person), the window opens on the shoot of the day (`ui/src/app/Today.svelte`). What it says is decided in `ui/src/lib/shoot.ts`, except the one answer about formatting, which stays in `ui/src/lib/cards.ts` for every screen.

- **The cards that are plugged in.** The button asks `banc-agent ingest --cards`, which looks at the removable disks (`banc_platform::volume::plugged`) and names those that are only a card. It reads the first two levels of a disk before anything else, so the disk of someone is left alone. Nothing looks at the disks before the click. One card never copied starts at once. Several are copied one after the other, by the window: what waits says so, and that the window must stay open. A card copied before is not copied again. Without a known card, the system asks for a folder, as everywhere else. macOS may ask once whether Banc can read removable volumes.
- **A question or a failure** holds the cards that wait: a person looks first.
- **The cards in hand** are the last one of each camera today, and any card of any day that nobody may format yet. The others are in the tracks of the day.
- **The day** is that of the last cards copied. It goes on until 6 hours after the last one, for a night shoot. After that, the page shows the next day, empty.
- **The project of the day** is the last one that got a card here, unless a newer one was created since. Its name is always on the page.
- **How long.** The agent says how fast the depots take the files, over the last 5 seconds (`AgentStatus::to_depot`). Without a speed, no time is shown.
- **Room** is counted in cards like those of the day. **Libérer de la place** shows there below two cards, and always in **Ce poste**. It only offers the files of cards in the state `safe`, among those that `project free --look` has proven, and says to format these cards first.
- **A card that becomes safe** gives the usual [notification](notifications.md), and a short sound while the window is open. The sound follows the same answer as the words, so never before the proof of the depot.

**The clips of the shoot** (`ui/src/app/Shots.svelte`, rules in `ui/src/lib/shots.ts`) are [the same list and the same search](projects.md#finding-a-clip) as in a project, by day, the latest first, then by camera and card. **Voir ses plans** on a card shows only its clips.

- **The first image of a clip** comes from its proxy, or else from the rush, through the same door as the player. The page reads three files at a time, and only near what is seen (`ui/src/app/frames.ts`). It keeps 160 images at most, in memory only. What the web view cannot read has no image, and says so.
- **Thousands of clips**: the ones of a card are only drawn when the card comes near. Their height is known before (`gridHeight`), so a jump to a day ends in the right place.

**The report of a day** (`ui/src/app/Report.svelte`, rules in `ui/src/lib/report.ts`) asks for nothing. It puts together the reports of the cards copied here, the clips of the team and [their notes](#good-takes-and-notes).

- **Copies**: "verified" only for a card in the state `safe`. The cards that another workstation copied are there too, by their clips, and the report says that it does not know their copies.
- **Lengths** are those that the cameras wrote. When one is missing, the report says "au moins".
- **Imprimer ou PDF** opens the window of the system. On paper, the styles of `@media print` leave the sheet alone. **Tableau CSV** has one line per clip, with the separators that the spreadsheets of the language expect. A note that starts like a formula is made harmless. The window writes the file where the person says, and nowhere else.
- Both look at the cards again first, since nobody checks a sheet that has left.

## Dropping anything

Drop files and folders on a project in the window, or press **Choisir des dossiers** or **Choisir des fichiers** under **Ajouter des fichiers**. Banc sorts them, shows where each group goes, and copies nothing before **Copier ces fichiers**.

```sh
banc add "Film" /Volumes/SSD/J02 ~/Musiques     # the plan, then a question
banc add "Film" /Volumes/SSD/J02 --plan         # the plan only
banc add "Film" /Volumes/SSD/J02 --set 2=D03/CamB --set 4=media
banc add "Film" --resume                        # after a cut
```

**Copier une carte** is for one card. Some cameras write their files with no folder that tells a card. Banc knows [some of them](cameras.md) by their names. For the others it asks.

### The sorting

`banc_agent::project::sort` is pure: it takes names, sizes and dates, and puts every file in exactly one group. `banc_agent::project::bring` lists the drops, asks the server, shows and copies. The kinds follow the lists of `consolidate` and [the cameras](cameras.md); there is no second list.

| Group | Goes to | |
|---|---|---|
| Card | `01_RUSHES/D03/CAM_A/CARD_01` | The folders of a camera at its top, at any depth of the drop, and nothing foreign in it |
| Loose rushes | the same | A guess, with its reason: camera format, piece of a card, names of a camera, name of the folder |
| Sound, images | `02_AUDIO/`, `03_GRAPHICS/` | `MUSIC`, `VOICE` or `SFX` when the name of a folder says it |
| Other videos | `04_VIDEOS/` | The window says to change it if they are rushes |
| Unknown | nowhere | Until the person says where |

- **The day** comes from the name of a folder, else from cards of the same date already copied here, else from the order of the dates. A night until the early morning counts with the day before. **The camera** comes from a name, else it is the next letter. What no reliable name gives is marked to be checked, and each can be corrected. Each correction asks for the plan again.
- **Subfolders are kept, with the name of the dropped folder**: `Tournage/Jazz/a.wav` goes to `02_AUDIO/Tournage/Jazz/a.wav`. People find their files by their folders, and flattening would bring two `01.wav` together. The name is not repeated when it says the target again (`Audio`, or `Musiques` in `02_AUDIO/MUSIC/`), nor taken from the top of a disk. A name that one system refuses is cleaned.
- **Music, voices, effects**: only the whole word in the name of a folder decides (`Musiques`, `Voix off`, `SFX`), never the name of a file. Two different answers, or none, leave the sound at the top of `02_AUDIO/`. The window says that it follows from a name. Classic projects have no such folders.
- **Left out, and named**: hidden files, links, what cannot be read, what is in the Banc volume or around it, paths too long. What macOS and Windows leave (`.DS_Store`, `._*`) is ignored.
- A group that has a problem is not copied, and says why. The others are.

### The copy

Cards and loose rushes go through [the same copy](#the-copy) as any card. The other files too: read, written apart, read back, then named in one step that fails if the name is taken. The same content already there is left alone. **Another content takes a number** (`theme 2.wav`), and nothing is replaced.

The plan carries a mark of the files listed. If one changed since, nothing is copied, and the person drops them again. What was agreed is kept in `.banc/ingest/order.json` until everything is copied, so a cut goes on with **Reprendre la copie**, without sorting again. A new drop takes its place. `.banc/ingest/assets.log` lists the assets that were copied.

**Only a whole card may be formatted.** Loose rushes have a line in the list of cards with "Copié, et sur le NAS" at the end: Banc saw only what was dropped, not the card. No notification tells about them.

## The folder of a card

The rules are pure functions in `banc_agent::project::ingest::plan`. The names come from [the layout of the project](projects.md#the-folders-of-a-project).

**The number.** One more than the highest number ever used for this day and camera, so a number is never used again. Banc looks at the server's list, retired files included, at the folders of this workstation, even empty, and at the reports of the copies started here. It asks the server for the list each time: this workstation may never have synchronized the project. Two digits at least, 999 at most.

**The same card again goes on in its folder**, after a cut, after more was shot on it, or when a colleague copied it. A folder is taken for the one of the card only if all of this is true:

1. every file that both have has the same name and the same size;
2. the folder has the whole card; or it has nothing else than files of the card (proxies aside), and either a report here has this exact list of names, sizes and dates, or a file of 1 MB or more is in both;
3. **the contents are the same**. The copy compares every file that both have, before it writes anything. It reads the card, and takes the other hash from the report, from the team's list, or from the disk.

**In doubt it is another card, and it gets a new folder.** Many cameras give the same names to each card (`C0001.MP4`, `MEDIAPRO.XML`), sometimes with the same sizes. A copy too many costs space, and two cards in one folder cannot be told apart again.

What the window shows before the copy is a quick guess: it compares both ends of 16 files at most. The copy has the last word, and the report names the folder.

**Cards of before.** In a [classic project](projects.md#the-folders-of-a-project), older versions of Banc put the cards right under `CamA/`. Nothing is moved or renamed there. Such a card copied again, or cut, goes on there, and the next one goes to `Carte01`. An older version on another workstation receives the new folders like any other path. Its own copies still go under `CamA/`.

### Two workstations at the same moment

Two people who copy two cards of one camera at the same time may both get `CARD_02`: each only sees the other's files once they are published. Nothing is lost or replaced:

- **Names in common, other contents**: the server keeps the first one published and refuses the other, which stays on its workstation. The card of the second person is not announced as safe. At the next synchronization, the window says that another workstation used this folder, and "Reprendre la copie" copies the card to a new one. The files refused stay in the first folder of this workstation, listed as different at each synchronization, until a person removes them. That card is not imported into Resolve from there.
- **No name in common**: both cards are published whole in one folder, and each is announced as safe on its own proofs. The folder mixes two cards, and Banc does not say it.

Only a number reserved on the server would prevent this. It does not exist.

## Before anything is copied

The copy does not start if one of these is found. The first three are listed with their files.

- a name that one of the three systems refuses, or a path too long once in the project: 512 bytes, `01_RUSHES/D03/CAM_A/CARD_01/` included;
- two names that differ only by their case;
- in the folder of this same card, a file that has not the size of the card's any more;
- a source inside the Banc volume, or that contains it;
- not enough space: what is left to copy, 1% and 256 MB;
- another copy running in this project.

What macOS and Windows leave on a card (`.DS_Store`, `._*`, `.Trashes`, `System Volume Information`...) is ignored. **Other hidden files and links are not copied, and the window names them**, also next to the message that allows formatting. Empty folders are not copied.

## The copy

The program runs as the user (`banc_agent::project::ingest`), never in the service. For each file:

1. It is read from the card, hashed, and written to `.banc/ingest/tmp/`. The synchronization never looks there.
2. The copy is flushed to the disk, then read back and hashed. Another hash stops everything.
3. It gets its name in one step, which fails if the name is taken. So a file under its final name is whole and verified, and a synchronization can publish it at once.

A file already there is compared by content with the one of the card: the same is kept, a damaged one stops the copy. At the end, the card is listed again: a file added or changed meanwhile stops the copy too.

**The card is only read.** Banc opens its files for reading and writes, renames or deletes nothing on it. The system itself may note the date of the last access or add its own files, as with any card that is plugged in.

**After an interruption**, "Reprendre la copie" does the same work again, in the same folder. The card is read whole once more, and so are the files already copied: one may have been damaged since, under the same date. They are not written again. A file cut in the middle starts from its beginning.

The program reads 1 MB at a time, whatever the size of the files. See [the measurements](measurements.md#copying-a-card).

### Each clip leaves at once

The proxies of a card are copied first, then the rest by name. Each file goes to the team as soon as its copy is verified and has its name (`ingest::copy_live`), so an editor may have the first proxies while the rushes are still being read. No timer and no look at the disk: the copy hands each file over. If the server is away, nothing is lost: the synchronization that follows the copy sends what did not leave. Then [who goes first](peer-files.md#who-goes-first) decides on the line.

### The rushes later

On a poor connection, `--rushes-later` sends the proxies only. The choice is a line of the report of the card, so a restart changes nothing. Every synchronization leaves these rushes out and counts them (`held`), and the card stays "Ne formatez pas". `banc-agent ingest --send-rushes "Film"` lets them go, for every card of the project. A computer that still holds rushes is not told that it can be turned off.

A proxy can therefore be at the team without its original, for as long as the person wants.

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
2. each copy here still has the size and the date it had when it was verified, or was [freed on purpose](projects.md#freeing-space) with that same content, while another machine than the depot had just proved to hold it;
3. each file is published in the project at its place, with the content that was read from the card;
4. **the depot proved that it holds that content.** What the server believes is not enough: a depot may have lost a file since. The workstation asks the depot itself, over the transfer protocol, for the last 16 KiB of the file. They arrive with the hashes that tie them to the hash and size of the whole file.

A depot that is off proves nothing, and the card waits. The window asks again every 10 seconds while a card waits; nothing runs when it is closed.

**A look asks the depot for 5 seconds at most**, for all the cards shown, then answers with what is known. The proofs are written down, so the next look goes on from there. The files are asked by pages, one of each card in turn: a card that the depot does not have yet is left after 16 misses in a row and does not hold up the others. All the files of a page go through one connection, 16 at a time ([measurements](measurements.md#asking-the-depot)).

A card whose files left the last workstation that had them is in the state `freed`: one verified copy, at the depot, and never the message. Until a card had the message once, [freeing](projects.md#freeing-space) leaves its files alone.

A depot that has lost a file notices when it is asked, and fetches it again from the workstation.

What it does not prove:

- The depot checked the whole file when it received it. When asked, it checks the size, the date and the last 16 KiB, not the whole file on its disk. The whole file is read again once a month ([monthly check](peer-files.md#monthly-check-of-the-depot)).
- A proof is kept with its date, which the window shows. The depot is not asked again about that file.
- An empty file has nothing to prove: the announcement of the depot counts.
- A copy damaged here later, under the same size and date, is only found when the file is read again.

## The report

One file per copy in `.banc/ingest/`, never published and never deleted. One JSON object per line: what was asked, each file with its hash, size and date, the end or the reason of the stop, then the proofs of the depot. A line that is cut or damaged makes the card incomplete, never safe. The window shows the last five cards of a project. A copy that was cut is no longer shown once a later one, from the same source to the same folder, is complete and has all its files.

The synchronization takes the hashes of these reports for the files whose size and date did not change. It saves one read, and a copy damaged since is not published in the place of the good one.

## Into Resolve

The files of a project [come into Resolve by themselves](#the-import) while it is open there. Under the cards, **Dans Resolve** shows where that stands, and has the button **Faire les proxys**. Both need the project open in Resolve, on the team's library. The code is in `banc_session::rushes`, and Resolve is only touched through [the bridge](resolve-bridge.md#rushes-and-proxies).

```sh
banc-session rushes "Film"            # what became of the last import and proxies
banc-session rushes --automatic "Film"   # what the session helper runs
banc-session rushes --import "Film"      # the same for a person, who tries again
banc-session rushes --link "Film"     # originals too, even with another framing
banc-session rushes --plan "Film"     # what there is to render
banc-session rushes --render "Film"
banc-session rushes --stop "Film"
```

The project is recognized by Resolve's identifier, checked again in each call, before and after each change. Another project or library: nothing is done.

### The import

Nobody has to ask. The session helper looks at the open project after each [observation of Resolve](resolve-bridge.md#the-background-observation), and starts `banc-session rushes --automatic` when files came or left since the last time (`banc_session::rushes::import`). An opening from Banc starts it at once. It adds no look at Resolve of its own.

- **Which files**: every file of the project that is on this workstation, the same as the one of the team, whoever added it. `banc_agent::project::importable` decides, and only reads. Exports, `Proxy/`, `.banc/`, versions, [the drawings of a review](projects.md#comments-of-an-export-in-the-timeline) and the side files of cameras stay out.
- **Held back**, and looked at again later: a card copied right now, not whole, or whose copy has a problem; a card or a sequence of which a media file is missing here, or that changed less than 5 minutes ago. A clip that comes later is better than a wrong one.
- **An original that is not here** comes in [as a clip of its proxy](#clips-on-their-proxies), if that one is here. Without a proxy it gives nothing, and the window names the folder.
- **Bins**: [the folders of the project](projects.md#the-folders-of-a-project), down to the one of the card. In a classic project, those of a card start at the day, and a card right under `CamA/`, copied by an older version, goes to the bin of the camera.
- **As Resolve reads them**: Banc gives Resolve the entries that it lists itself in the folders of the card. A spanned clip is one entry, and Banc groups [the images of a sequence](#image-sequences). An entry comes in only if every file of it is here and new to the team.
- **Never twice**: a clip whose path is already anywhere in the Media Pool, in the form of any system, is left alone, and a bin that exists is used.

- **What the camera wrote**: a new clip gets [what Banc read in it](cameras.md#in-resolve), in the fields that Resolve left empty.

#### Once for the whole team

The server remembers each file that had a clip (`project_files.in_resolve_at`, `banc_server::in_resolve`), and Banc never offers it again. **So a clip that someone deletes, moves or renames stays as they left it**, on every workstation. The server keeps it because it must hold for a machine that joins later, survive the loss of this one, and be in the nightly backup. It is not in Resolve, where a mark on a clip goes away with the clip.

- A new revision of the file and its retirement keep the mark. A file at another path is another file.
- Files that a person imported from elsewhere, and those of a [project begun without Banc](#a-project-begun-without-banc), have their clip already: they are marked in the commit that publishes them.
- When the admin says that the project was [deleted in Resolve](projects.md#which-project-of-resolve), the marks go, except those of the files that its last version already knew: the project is made again from it.

#### One machine at a time

The Media Pool is shared, and two machines have the same files to add. The server gives the turn to one (`Request::ImportTurn`), for 10 minutes that the import renews before each call. The others wait and try again.

1. Take the turn, then ask for the files without a mark: nobody else can be adding them.
2. Give them to Resolve, a few seconds at a time.
3. Tell the server which ones are in the Media Pool, after each call.
4. Give the turn back.

A cut between 2 and 3 adds nothing twice: the next import finds the clips there, and only marks them. Without the server, nothing is imported.

#### Leaving the person alone

- **Short calls**: Resolve answers nobody while it reads files. Each call stops after about 10 seconds, between two entries, and Resolve is free between two calls. The window counts the files, and **Arrêter** stops after the current call. It then stays stopped, for this project on this workstation, until **Reprendre le rangement**.
- **The bin and the selected clip** come back after each call. With several clips selected, nothing is done: they could not all be selected again. If the person opens another bin meanwhile, Banc stops there and leaves them in it.
- **Not now**: while Resolve renders or shows a dialog, during a consolidation, the proxies or another import, and before a person agreed to the plan of a project begun without Banc. A bin held by a colleague is tried again later, with a quiet line in the window.
- **Tries** are spaced out, from a minute to about an hour, and start again at once when files came.
- **What Resolve refuses** or does not read is kept in `.banc/proxies/tried.json`, and not given again on this workstation before **Réessayer** or another version of Resolve. It is not marked: another workstation may read it. Refused files are listed. Files that Resolve does not read are listed only if a person would look for them.

#### Clips on their proxies

On a shoot, the proxies of the camera arrive first, and the originals hours or days later. So nobody waits for them: Resolve gets a clip of the proxy, and the clip gets its original later, in the same timelines (`banc_session::rushes::link`).

- **Which proxy goes with which original**: `Proxy/<name of the original>.<extension>`, beside it, whatever the camera calls it on its card (`banc_proto::proxies`). Moving pictures only. Two originals with one name are never guessed.
- **One clip for both**: the server marks the proxy and its original together, so the original never comes in as a second clip, nor the proxy after its original. `project_files.proxy_clip_at` says that the clip was made from the proxy, `proxy_replaced_at` that it is over. Both are in the nightly backup, like the rest of the database.
- **The original comes** on a workstation that has the project open, since it keeps **Tout**, or fetched those of the timeline: the next import gives it to the clip, in the turn of this machine. [`link_originals`](resolve-bridge.md#originals-for-clips-on-their-proxies) proves that the length, the frame rate, the start and every timeline are the same, and links the proxy. The clip is then like any other. A workstation with **Proxys seulement** sees it offline with its proxy, which plays.
- **A doubt waits for a person**: an original of another shape than its proxy (open gate against 16:9, anamorphic), or with other sound tracks, may move the framing or the sound of a timeline that uses it. The window lists them with **Relier quand même**, for all of them at once. A clip that no timeline uses is linked without asking.
- **One difference stops it**: the clip goes back to its proxy, no other one is touched on this version of Resolve, a notification tells the person, and **Relier quand même** goes on. Another version of Resolve gets its chance.
- **A grade made on the proxy** may look otherwise on the original, above all from H.264 to raw. Banc cannot judge a color: it links, and lists these clips.
- **What a person did stays**: a clip that they renamed or moved is followed by its file. One that they linked themselves is taken as done. One that they deleted is given up after a day, or ten minutes when someone asks: before that, this Resolve may only not see it yet.
- **Nobody edits in the dark**: the project says how many clips are left, in the window and in `banc proxies`. A [render in Resolve](projects.md#renders-made-in-resolve) from proxies is told at once and stays marked in **Exports**, the [queue](render-queue.md#doing-a-job) refuses it, and [archiving](projects.md#archiving-a-project) asks.
- **No workstation with Resolve has the originals**: the clips stay on their proxies and the count stays. **Récupérer ceux de la timeline** fetches the originals that the clips on proxies stand for, and the rest follows.

An older Banc asks for what it knows: it never sees these proxies, and may bring in nothing for them. It is not offered an original whose proxy has a clip.

#### Image sequences

Resolve [lists them one image at a time](resolve-behavior.md#image-sequences). Banc gives it the pattern of the names instead, and gets one clip. In doubt, the images come in one by one (`runs_of_images` in `rushes.py`):

- **A sequence** has the same folder, the same name before the number, the same extension, 4 to 7 digits, always as many, and at least 5 images that follow each other.
- **Formats**: CIN, DPX, EXR, PNG, TGA, TIFF. Never JPEG nor raw formats, and never names like `IMG_`, `DSC_`, `DJI_` or `Scan`: those are photos.
- **A hole** makes two sequences. So does an image that Banc did not verify: nothing goes over it.
- **A `%`** in the path: one by one, since Resolve would read it as a part of the pattern.
- **A sequence that grew** is the same one, and is not imported again: its new images stay out. A person gives the new length to its clip in Resolve.
- **Images already there one by one**, from an older version of Banc: the others come in the same way.
- **If Resolve refuses the pattern**, the images come in one by one.

### Good takes and notes

Whoever looks at a clip may mark it as a good take and write a few words, 300 characters at most, on one line. It is saved while they write.

- **By the place of the clip**, not by its content (`key_of_clip`): the proxy has the same note as its rush, and a note can be there before the rush left.
- **Written on the disk first** (`banc_agent::project::notes`, one file per clip in `.banc/notes/`), then sent. Without a network it leaves with the next synchronization, and the window says so. What the team said is in `.banc/notes.json`.
- **Nobody's words are lost**: a note is sent with what its author had seen. If someone else wrote meanwhile, the server keeps both, one after the other. The mark is the last one given.
- **In Resolve**, with the import and in its turn (`banc_session::rushes::note`): a green flag for a good take, and the words in the comments of the clip. The server keeps what Banc put there (`in_resolve`), whichever workstation did it. A flag or words that differ are those of a person, and stay as they are, also when they took away those of Banc.
- **When**: a note makes no notice. A workstation learns it with its next synchronization, at most 5 minutes later while Resolve is open. A note whose clip is not in the Media Pool yet waits for it.

A project that gets another project of Resolve starts again: the server forgets what Banc had put in the old one.

### The proxies

**Faire les proxys** lists first what there is to do: the number of clips, their duration, an estimate of the space (never less than DNxHR needs) and the clips left out. Nothing starts before a second click. **Resolve cannot be used while it renders.** Banc renders one clip after the other, so a stop loses one proxy at most. The window can be closed.

For each clip:

1. Resolve must not be rendering, and the disk must have room. During a render, Resolve hides its library and refuses every change.
2. Banc writes in `.banc/proxies/state.json` what it is about to make in Resolve.
3. It makes a temporary bin and timeline, adds its job, puts the render settings of the person back, [saves the project](resolve-bridge.md#starting-a-render), and starts this job only.
4. It asks how the render goes every 5 seconds. At 100% without error, there must be one file, whose size is stable. A stop waits until Resolve says that the render is over, then cleans.
5. Resolve reads this file: number of frames, frame rate and start timecode must be those of the original. The original must not have changed.
6. The file goes from `.banc/proxies/` to `Proxy/` beside the original, under the name of the original, in one step that fails if the name is taken. **The synchronization sees it only now.**
7. The clip is linked to it, and the link is read back.

The size is the one of the original, brought down to 1920×1080, with its shape. The format is the one of the project's template.

A proxy that is already in `Proxy/`, made with any tool, is never rendered again: it is compared the same way, then linked. One that is different is listed, and stays.

| Left without a proxy | Why |
|---|---|
| Image sequence, still image | no proxy of one file per clip |
| A clip with an input LUT | the LUT would be burnt into the proxy |
| Two rushes of one folder that differ by their extension only | they would have the same proxy |
| A file changed less than a minute ago | it may still be written |
| A proxy that the team has and not this workstation | synchronize |

A clip that fails is listed with its reason and the others go on. What stops everything: a render of the person, no space, the volume unplugged, Resolve closed or on another project, a stop in Resolve, a render that does not advance for 30 minutes.

### What a cut leaves

| Cut | What is left | Who removes it |
|---|---|---|
| During the import | the clips already added, in their bins | nobody: the next import goes on from there |
| Before the render starts | in Resolve, one bin, one timeline, one render preset and up to three jobs, all named or made with `Banc proxy ...`; the render settings may be those of the proxy | the next import, plan, render or stop. It loads the settings of the person from the preset |
| During the render | the same bin and timeline and one job, which goes on by itself in Resolve; a file in `.banc/proxies/` | the same. While it renders, only "Arrêter" or "Retirer maintenant" stops it |
| Between the render and the link | a proxy in `Proxy/`, whole and verified, not linked yet | the next run links it |

After a cut, Resolve may show the temporary timeline or bin rather than those the person had. Banc says in the window that something is left. A bin of Banc in which a person put something is not deleted.

If the render settings do not come back as they were, Banc says so and renders no other proxy with this version of Resolve, until "J'ai vérifié, reprendre".

### Not covered

- "À la fermeture du projet" is not offered: Banc would have to open again a project that the person just closed.
- Making a proxy has not run on a real Resolve. The checks `media_storage` and `proxy_command` of the [self-test](resolve-bridge.md#the-self-test) try it.
- The sound channels are not compared. A clip with a pixel aspect ratio other than 1 is not detected.
- Two workstations that render the same clip at the same time both do the work. The server keeps the first proxy, and the other is reported.
- A subclip has fewer frames than its file: it is "another take", and stays on its proxy.
- The clips inside a compound or multicam clip are not counted by the warning of a render.
- If a draft has to be rendered from proxies, a person does it in Resolve, not in the queue.
- A clip deleted by a person counts as "on its proxy" until its original comes, or until someone asks.
- An older Banc in the same project may offer to make a proxy of a clip that is on its proxy.
- A clip that someone deleted before this version of Banc has no mark, and comes back once.
- If Resolve closes without saving after an import, the clips are lost and their files stay marked: a person imports them by hand. Resolve's live save, on by default, avoids it.
- A bin that a colleague made a moment ago may not be seen yet, and be made twice.
- Only a real Resolve can tell how long it takes per file, whether playback suffers, whether a new project asks for its frame rate at the first clip, and how soon colleagues see the clips. The check `import_beside` of the self-test measures the first one.
- A version made during a render may hold the temporary timeline.

## A project begun without Banc

[Bringing one in](projects.md#a-project-begun-without-banc) copies its cards with the same code, in `01_RUSHES/D01/CAM_REPRISE/`. Their reports are marked `loose`, even for a whole card, and `existing`: they are not in the list of the cards, no notification tells about them, and [the import](#the-import) leaves them alone, because their clips are in the project already.

## Limits

- Plugging a card in proposes nothing: a person clicks.
- The proxies that a camera wrote on another card than its clips are copied and [not linked](cameras.md#where-a-proxy-goes).
- The server must answer when the copy starts, to know the project.
- No button to stop a copy. Unplugging the card stops it, and nothing is lost.
- While the window is closed, a [notification](notifications.md) tells once that a card is safe. It does not come back if the word is taken back later: look in the window before formatting.
- A rush moved on purpose shows as changed.
- While a card copied again is compared with its folder, there is no new report: a window opened then shows the card as it was. A cut at that moment loses only this comparison.

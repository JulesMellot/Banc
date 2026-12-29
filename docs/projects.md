# Shared projects

A project is a folder that has the same content on every workstation, at the same path. [Opening it in Resolve](#opening-in-resolve) gives it a project of the shared library.

## Using it

In the window of a connected workstation: **Nouveau projet**, then **Ouvrir dans Resolve**, or **Récupérer sans ouvrir Resolve**. The first synchronization creates the Banc volume and [the folders](#the-folders-of-a-project). Put files in them: they leave at the next synchronization. Or [drop them on the window](ingest.md#dropping-anything), and Banc sorts them. To copy a camera card, use [**Copier une carte**](ingest.md) instead: it checks the copy. The web admin lists the projects and how many of their files the depot holds.

The same from a terminal, as the editor:

```sh
banc-agent project create "Film"
banc-agent project templates
banc-agent project create --template 1 "Clip"
banc-agent project sync "Film"
banc-agent project sync --originals "Film"
banc-session originals "Film"
banc-agent project keep "Film" nothing
banc-agent project free --look "Film"
banc-agent project restore --revision 2 --base 5 "Film" "03_GRAPHICS/logo.png"
banc-agent project list
banc-agent project refile-exports "Film"
```

`--volume <dir>` uses another folder than the Banc volume, for development. Each command prints JSON, one object per line, `progress` lines first for `sync` and `keep`.

The server and the agents must all be updated. An older server does not answer project requests.

## The folders of a project

```
01_RUSHES/D01/CAM_A/CARD_01
02_AUDIO/MUSIC, VOICE, SFX
03_GRAPHICS
04_VIDEOS        (stock, archives, added videos)
05_EXPORTS
```

Resolve shows bins with the same names, in the same order.

**Two layouts live side by side, for good.** A project made before these names, or by a Banc that does not know them, is `classic`, and the others are `numbered`. A project never changes from one to the other: the paths that Resolve keeps contain the names.

| | Classic | Numbered |
|---|---|---|
| Rushes | `Rushes/D01/CamA/Carte01` | `01_RUSHES/D01/CAM_A/CARD_01` |
| Sounds | `Audio` | `02_AUDIO`, with `MUSIC`, `VOICE` and `SFX` |
| Images | `Graphics` | `03_GRAPHICS` |
| Added videos | `Media` | `04_VIDEOS` |
| Exports | `Exports` | `05_EXPORTS` |
| Bins of the rushes | `D01`, `CamA`, `Carte01` | `01_RUSHES`, `D01`, `CAM_A`, `CARD_01` |

These documents write the numbered names. `banc_proto::folders` is the only place that names a folder, `ui/src/lib/folders.ts` says the same to the interface, and `crates/banc-proto/tests/folders.json` holds both to the same answers. The scripts for Resolve only recognize the folder of the rushes and the one of the drawings, in either layout. The server keeps the layout of each project (`projects.layout`), and the workstation writes it in `.banc/layout` for the programs that do not ask the server.

Every workstation makes all the folders, empty ones included. An empty folder is never synchronized. Case does not count: `01_rushes` is `01_RUSHES`, as macOS and Windows see it.

### A Banc that does not know the numbered folders

An older agent would take `01_RUSHES/` for media: it would fetch every rush everywhere, and publish what changes in them. So it is never told that such a project exists.

- **The agent says that it knows them** when it connects (`Hello::numbered_folders`, kept in `machines`), and each program says it again when it asks for the list (`Request::List`). Both are needed: the command, the helper and the service of one machine may be of different versions for a moment.
- **The server alone holds back.** `projects::is_beyond` answers "unknown project" to every request that names it, and keeps its notices and its renders away. Nothing depends on the older program.
- **A workstation that is behind can still make a project**: the server gives it the classic folders. So does an older server, which ignores the field.
- **It is named, to the others**: under **Nouveau projet** and in the project in the window, in the web admin on the first page, in the list of the machines and in the project, and by `banc projects`. The older Banc itself only shows its own update.
- **A depot that is behind loses nothing.** It is told contents by their hash, never a path nor a class, so it keeps the files of these projects like all the others, and what it proves is true.

### Exports beside their folder

In a numbered project, `Export/`, `Exports/` or `05-EXPORT/` at the top holds exports, and `Rush/` holds rushes. Everyone who sees the project has this rule.

In a classic project, `Export/` holds media files, for good: an older agent reads it so, and one file cannot have two classes in a team. Banc helps instead. **Exports** and the page of the NAS say that these files cannot be shared, and the window offers to put them in `Exports/`. `banc refile-exports` does the same. The file is published at its second place, then retired from the first, and a cut between the two is finished by the next try. Nothing is moved or deleted on a disk. A colorist cannot do it, as for [any retired file](#who-may-do-it).

## What a synchronization does

The class follows from the path and from [the layout of the project](#the-folders-of-a-project). The distribution is that of a workstation where nobody [chose anything else](#what-a-workstation-keeps).

| Path | Class | Distribution | May change |
|---|---|---|---|
| `01_RUSHES/**/Proxy/**` | proxy | automatic | no |
| `01_RUSHES/**` | original | on request | no |
| `05_EXPORTS/**` | export | on request | no |
| everything else | media | automatic | yes, with revisions |

- **New or modified here**: hashed, handed to the agent, then committed with the revision it started from. A file whose size and date did not change is not read again.
- **New elsewhere**: fetched, verified, and put in place in one step. A file that changed on the disk in the meantime is left alone.
- **Modified on both sides**: the first publication keeps the path. The second becomes `logo (Paul, 11-11).png`, and both workstations end up with both files. The date is in UTC.
- **A rush, proxy or export with another content**: reported, never shared. To get the published one back, move the file away and synchronize, with `--originals` for a rush.
- **Deleted here**: comes back at the next synchronization, except rushes and exports, which wait for a request unless the choice is **Tout**, and files [freed on purpose](#freeing-space). Nobody else loses the file.
- **Not shared**: hidden files, `Thumbs.db`, `desktop.ini`, symbolic links. Names that do not exist on the three systems (`what?.wav`, `nul.wav`) are reported.
- **Damaged on the disk**: a file whose content no longer matches its hash is not sent to anyone. The next synchronization reports it.
- **Unplugged disk**: a missing volume is an error, never an empty project. See [below](#an-unplugged-disk).

- **What the cameras wrote in the clips**: read once the files went, for 10 seconds at most, and told to the team. See [cameras](cameras.md#for-the-whole-team).

`.banc/index.json` in the project keeps what this workstation knows. Deleting it only costs a new hash of every file. `.banc/ingest/` holds the [reports of the cards](ingest.md#the-report). Deleting the index also brings back the [freed](#freeing-space) proxies and media.

## Without anyone asking

The session helper synchronizes every project already on the workstation, that is, whose folder was synchronized once: regularly while DaVinci Resolve is open, and on news of the others while it is closed. The first synchronization is a click, on **Ouvrir dans Resolve** or **Récupérer sans ouvrir Resolve**. The window has no button to synchronize as long as this works. It offers one after a failure, when nothing came for 15 minutes with Resolve open, or with Resolve closed, when files wait here to be sent or did not arrive (`syncOffer` in `ui/src/lib/project.ts`).

| When | What |
|---|---|
| Resolve opens (seen within 30 seconds) | every project |
| another workstation published in a project, or an admin archived or reopened it, Resolve open or not | that project, 3 seconds later, with everything that changed meanwhile |
| the workstation gets its connection to the server, Resolve open or not | every project, not more than once in 5 minutes while Resolve is closed |
| every 5 minutes while Resolve is open | every project: this is how a file added here is noticed |
| Resolve closes (seen within 30 seconds) | every project |
| files that this workstation does not keep wait for the depot, or for Resolve to close | that project, after a minute, then less and less often, up to every 30 minutes, until they went |

- **At rest with Resolve closed, nothing is polled.** The helper waits for an answer of the service, which waits for a notice of the server. A synchronization starts, then all is quiet again. A workstation without a project does not even wait.
- **The helper decides, nobody commands it.** The server's notice is a project number. The helper runs `banc-agent project sync --automatic`, as the user, like the window does. The rules are pure functions in `banc_session::sync::plan`.
- **Never twice at once.** A notice received during a run makes another run after it. If someone synchronizes by hand, the folder is locked and the helper comes back later. Two projects run side by side at most.
- **Its own changes** are not announced to a workstation. A burst of publications gives the others one notice every 2 seconds at most.
- **A file still being written waits.** A new or modified file is looked at twice, 2 seconds apart: same size, same date, and nothing written in the last 2 seconds. Without a person asking, a rush, a proxy or an export must be untouched for a minute, because once published it can never be corrected. The helper tries again after 15 seconds, then 30, up to 5 minutes. An export waits 3 minutes, so that the helper has time to read the render queue: a render that is not over, or was stopped, [is never published](#renders-made-in-resolve). Another program that writes nothing for that long can still be caught out.
- **With Resolve closed**, what could not go or come is tried 5 times in all, for some minutes, then waits for the next news, the next opening, or a click. A file added by hand with Resolve closed leaves with the next synchronization, whatever started it.
- **Rushes and exports of the others** come by themselves with the choice [**Tout**](#what-a-workstation-keeps), and on request otherwise.

`.banc/last.json` keeps how the last synchronization went, by hand or not, and the conflicts of the last 7 days. The window reads it: date, files waiting, conflicts. A conflict also changes the line of the tray icon, until someone clicks it. Both people also get a [notification](notifications.md), except whoever synchronizes from the window.

## Before turning a computer off

**Vérifier avant d'éteindre**, in **Ce poste**, publishes every project of the workstation, then sends to [the cache of the VPS](peer-files.md#the-cache-of-the-vps) the proxies and media that no depot has yet. It then says one of two things: this computer can be turned off, or not yet and why. **Banc never turns it off itself.**

| State | Meaning |
|---|---|
| `ready` | The others have every proxy and media without this computer |
| `unpublished` | Some files could not be published. The projects are named |
| `cache_off` | The server has no cache, and the depot does not have everything |
| `cache_full` | The cache is full of files that the depot has not taken yet |
| `cache_busy` | The server receives too many files at once |
| `rendering` | Resolve renders: nothing leaves meanwhile |
| `interrupted` | The sending was cut. It resumes where it was |

Rushes, exports and versions never go to the cache. They wait for the depot on this computer, which does not prevent the `ready` state, since the others only miss the proxies: the text always says how many are left. Turning the computer off loses nothing, whatever the state.

`banc-agent project hand-over` does the same without the window. It fetches nothing.

## Originals of a timeline

**Récupérer ceux de la timeline**, beside the rushes under **Médias**, fetches the files that the timeline shown in Resolve uses, and no other rush. The project must be open in Resolve, on the team's library, and have been opened once from Banc on this workstation: that is how Banc knows its identifier.

1. `banc-session originals` asks Resolve for [the files of the timeline](resolve-bridge.md#the-files-of-a-timeline), then `banc-agent project originals` finds them among those of the project. Nothing is fetched yet: the window shows the number of files, their size and the free space.
2. A second click runs `banc-agent project sync --listed`. It is an ordinary synchronization, as the user, that also fetches the files shown, whatever the timeline became in between.

Both lists go through standard input as a JSON array: a timeline can use more clips than a Windows command line can hold. The service and the server have no new request, so an older one does not matter.

**Which file is it.** Resolve gives a path as it was written on the system that imported the clip. `/Volumes/Banc/Film/…` and `B:\Film\…` lead to the same file. Case does not count, nor the way macOS writes accents, unless two files differ only by that. The path is then looked up among the published files: nothing else is ever asked for.

| In the timeline | What Banc does |
|---|---|
| A file already here | Counted as here, neither in the size nor fetched. If its content is not the published one, the synchronization says so |
| An image sequence, `plan.[0001-0240].dpx` | Fetches the images of that range. If some were never published, it fetches the others and says so |
| A RED clip in its `.RDC` folder, a `.braw` with its `.sidecar` | Fetches the whole folder, or the sidecar too |
| A file of the project that nobody published | Named |
| A file outside the project's folder: Downloads, another project | Named, not fetched |
| A compound or multicam clip that cannot be opened | Named. Its files are not counted |
| Titles, generators | Counted |

**Space.** A file being received takes [twice its size](#space-on-the-disk), and four are received at once. The window therefore refuses if the volume cannot hold everything plus the four largest once more. The synchronization checks again that what is left fits, before any download.

**Cut on the way.** What is complete is in place, and a file cut in the middle goes on from the parts already verified. **Reprendre**, or the same button later, only asks for the rest. A file that nobody can give now is named, and the others arrive. While Banc receives these files, the automatic synchronization of the project waits.

Limits: what a cut download already took on the disk is not deducted if the window was closed since, so a nearly full disk may be refused although the rest would fit. The other files of a camera folder (Sony, Canon) are not fetched with the clip.

## Finding a clip

**Retrouver un rush**, at the top of **Médias**, finds a clip by its name, its day, its camera, its card, a time code, or [what the camera wrote](cameras.md#what-the-camera-wrote-in-its-clips). A clip has to have every word, in any order. In a terminal: `banc find <project> <words>`.

| Typed | Finds |
|---|---|
| `a003c012`, `cam_a card_02`, `cama card2` | the name of the file and of its folders |
| `d3`, `15/08`, `15/8/2026` | the day of the shoot, or the date of the camera |
| `10:12`, `10:12:05` | the clips that were running in that minute, or at that second |
| `fx6`, `iso800`, `35mm`, `f2,8`, `100fps`, `12/3` | the camera, its settings, the scene and the take |

`banc-agent project clips` gives the whole list once, each clip with the text that it is found by (`banc_agent::project::find`). The window compares the words itself (`ui/src/lib/find.ts`), so that the answer comes while one types. The terminal compares them in Rust, and `crates/banc-agent/tests/find.json` holds both to the same answers. The list has every rush of the team, here or not, those that are only here, and the proxies whose rush did not come yet.

The words of [a note](ingest.md#good-takes-and-notes) find their clip too.

**Looking at it.** The clip opens under its line: the first image, then the clip plays. The window tries the proxy, then the rush. It never converts, and ships no decoder: what the web view of the system cannot read is not shown. It then says why, offers **Montrer le fichier**, and to fetch the proxy when the team has one.

**The door of the web view** (`ui/src-tauri/src/clips.rs`): the page asks the address `banc-clip:` for `<project>/<path in the project>`. Only the rushes and the proxies of a project go through, opened with `banc_platform::volume::open_file`, which follows no link. Everything else is "not found", without saying more. The file goes by pieces of 1 MB, so a rush of 200 GB takes no memory. The asset protocol of Tauri stays off: it would take paths of the disk.

**Not sure yet**: on Linux, the web view may refuse to play from an address like this one. The window then says that it cannot play the clip, and **Montrer le fichier** stays.

## History, restoring, retired files

**Tous les fichiers**, under **Fichiers** in each project of the window, finds a file by a part of its path and lists its revisions: who published each one, from which machine, when, and whether somebody still holds it. The web admin shows the same lists, to read only. Both come from the server by pages of 32.

### Restoring

A restoration is a publication like any other. It makes a new revision with the content of the old one, and changes or removes none.

1. This workstation gets the old content first, from the depot or whoever has it, and verifies it. If nobody can give it, Banc says so and nothing changes.
2. The server records it with the revision that was the current one when the person clicked. If someone published in between, their revision keeps the path and the restored content goes beside it, as `logo (Paul, 11-11).png`.
3. The project is synchronized. The other workstations receive the file like any modified one.

With the disk of the Banc volume unplugged, the lists can still be read, but the window neither restores nor retires, and a restoration stops with `volume_missing` before it asks for anything.

The content fetched in step 1 stays in the service's private store if step 2 is refused, until freeing space exists.

### Retired files

**Retirer du projet** stops giving a file to those who do not have it. Its revisions and its content stay, in the depot too, and **Remettre dans le projet** undoes it. Nothing is deleted anywhere: only [erasing an archived project](#deleting-the-content-of-an-archived-project) does that.

| On a workstation | What the synchronization does |
|---|---|
| The file is not here, or was deleted here | Nothing. It does not arrive, not even with the originals |
| It is here, as it was when retired | Nothing. It stays, and is still served to who asks for its content |
| It is here in an older revision: the workstation was away | Nothing. It stays as it is, even if the index was lost |
| It was changed here since the last revision | Published as a new revision, which brings the file back for everyone |
| Another file was put under the same path | The same: it becomes the next revision. The previous ones stay in the history |
| It was changed from a revision that was no longer the last | Published beside it, under a derived name. The file stays retired |
| A rush, a proxy or an export with another content | Reported, as for any file of these classes |
| A timeline uses it and it is not here | **Récupérer les originaux** names it, and does not fetch it |

Putting back the very same content does not bring the file back: use the button. A retired file does not count in the size of the project.

**An agent that does not know retired files** goes on as before: it keeps the file, and still receives it if it does not have it. It does not publish it again. Once updated, it reads the list again from the start, once. A newer agent with an older server gets an error in this panel only: update the server first.

### Who may do it

| Action | Who | Event on the server |
|---|---|---|
| Restore | everyone who can publish: every machine but the depot | `project_file_restored` |
| Retire, bring back | admins and editors, on a workstation | `project_file_retired`, `project_file_returned` |
| Rename a project | the admin, in the web admin | `project_renamed` |

A colorist and a camera assistant can restore, which takes nothing away from anyone, but not retire. The server checks each of them. A file that comes back because someone works on it also gives `project_file_returned`.

### Renaming a project

**Renommer**, in the web admin, changes the name that is shown, and nothing else. The folder keeps its name on every workstation, and so does the project in Resolve. Resolve keeps the full path of each clip, with this folder in it: renaming it would put every timeline offline, at a different moment on each workstation. The first name is shown under the new one. The command line only knows the first name, which no other project can take.

## Opening in Resolve

**Ouvrir dans Resolve** runs `banc-session open <project>`, which prints one JSON line per state and ends with `opened` or `blocked`.

1. The workstation is checked: enrolled, Resolve in the right version, required packages installed (`WorkstationReport::block`), and a shared library on the server.
2. If this workstation [keeps nothing](#what-a-workstation-keeps) of the project, nothing opens, and the window offers to come back (`project_offloaded`).
3. The project is synchronized. If an automatic file did not arrive, the opening stops and names it. If some were [freed](#freeing-space), it asks whether to fetch them (`files_freed`).
4. Resolve is started if it is closed, once. It gets 60 seconds to appear and 4 minutes to be ready. A Resolve already open gets a minute to answer.
5. Resolve goes to the team's library.
6. The project is opened, or created there, then set up.
7. Its files [come into the Media Pool](ingest.md#the-import), in bins like its folders. The opening does not wait for the end.

While Resolve renders, it changes neither library nor project: the window says to wait for the end (`resolve_rendering`). When Resolve [seems to wait for an answer](resolve-bridge.md#while-a-dialog-waits), it says to look at Resolve and answer (`resolve_dialog`).

**At the same time as something else.** Only one synchronization runs in a project, whoever started it. An opening waits for the other one for 2 minutes, then says that the project is being synchronized: publishing a big card can take longer than that. A [card being copied](ingest.md) does not prevent the opening, which publishes the files already verified on the way. One opening at a time per user.

**An open project stays open.** The answer is `project_open`, and the window offers to save it and go on (`--close-project`).

### Which project of Resolve

The server keeps, for each project, the identifier Resolve gave to its own (`resolve_projects`). `.banc/resolve.json` is this workstation's copy, written before the server is told: an opening cut short finds its project again instead of making a second one.

- **A name proves nothing.** Another project with the same name is left alone, and ours keeps the name `Film (1a2b3c4d)`, with the start of its identifier in Banc.
- **Renamed in Resolve**, it is found by its identifier. Banc looks through the library for 90 seconds at most, opening other projects on the way. If Resolve refuses the project that has the known name, because someone has it open for instance, Banc stops at once and opens no other. If it is not found, open it by hand in Resolve and press the button again: Banc recognizes it.
- **Deleted in Resolve**, it is not made again silently. An admin clicks "Supprimé dans Resolve ?" in the web admin, and the next opening creates a new one. A project that was [archived](#archiving-a-project) once starts again from its newest version instead of an empty one.

### Two people at once

The server lets one machine at a time create the project, for 5 minutes. The other waits, 90 seconds at most, then opens the same one. If two are created all the same, for instance after a cut network, the first one the server hears of wins. The other stays in the library, and the window gives its name.

If the first person is stopped after taking their turn, because a project is open and they do not agree to close it, the others are told that the project is being created until the 5 minutes are over.

### Settings

An admin makes the templates in the web admin. A project keeps the settings of its template as they were when it was created. They are data to check, on both sides: closed lists and ranges (`banc_proto::template`).

| Setting | When |
|---|---|
| Resolution, frame rate, color management with its spaces, scaling of other sizes | once, in a new and empty project |
| Render folder | at each opening, in the project's folder |
| Cache and stills | at each opening, on the workstation's own disk: `/Users/Shared/Banc`, `C:\Users\Public\Banc` or `/var/lib/banc-resolve` |
| Proxy location, "Render in Place" | by hand: Resolve has no documented key. The window says so when the project is created |
| Proxy format | when Banc [makes the proxies](ingest.md#the-proxies) |

A setting that Resolve refuses is listed in the window. The project is open all the same. The capture folder is left alone: Resolve refuses it on both systems, and what someone records elsewhere is [moved into the project](#files-imported-from-elsewhere).

What the admin leaves on "Réglage de Resolve" is not sent, and Resolve keeps its default. `Template::is_valid` refuses a setting that the color management does not have. The names of the camera spaces are not confirmed on a real Resolve: the `color_settings` check tries each one.

An agent up to 0.18 does not read the values added since (`aces_cc`, the frame rates above 60 and 47.952 and 48, every proxy format but DNxHR LB and SQ). Update the workstations before using them.

Resolve keeps the cache and stills folders in the project, which is shared. Their path is therefore the same on every machine of an OS, and Banc does not write it again when it is already right. Two Macs, or two PCs, do not disturb each other. For a Mac and a PC, see [below](#a-mac-and-a-pc-in-one-project).

### Several people in one project

Resolve does the sharing and the locking. Banc adds four things around it.

**Turning collaboration on.** Resolve's documented scripting interface has no function for it, nor any to read whether it is on. The window gives the instruction once, to the person who created the project: File > Multiple User Collaboration. If Resolve refuses a project that someone else has open, the window names that person and gives the same instruction (`in_use`). Without collaboration, Resolve refuses with a dialog that offers to open the project for reading only, and never answers Banc: after 3 minutes the window says the same, and to choose **Annuler** in Resolve. Banc does not see that someone chose to read only.

**Who has it open.** The window shows it beside the name of each project in the list, before anyone clicks.

- While Resolve is open and the tunnel too, the session helper [observes Resolve](resolve-bridge.md#the-interface) once a minute and tells the server the identifier of the open project (`Request::Present`). An opening from Banc tells it at once. When Resolve closes, it says so once.
- A project of another library is never told. One of the team's library that Banc does not know counts as none.
- The server keeps one line per enrolled workstation, in memory only. It forgets a workstation after 3 minutes of silence: a computer that sleeps, crashes or loses its network disappears by itself. A project closed while Resolve stays open disappears within a minute.
- While Resolve renders, it does [not say which library is open](resolve-bridge.md#while-resolve-renders). The project told just before stays told, and is followed by its identifier. A project opened less than a minute before its render is told once the render is over.
- It is information, never a lock: it prevents nothing, and the server can do nothing with it on a workstation. 64 workstations at most are listed.
- The window asks when it opens, when a person comes back to it, and every 30 seconds while Resolve is open.

**A slow or cut link.** See [the workstation](workstation.md#latency-and-cuts).

**Files first.** An opening stops if an automatic file is missing, as in step 2 above.

A file that someone imports from elsewhere is [moved into the project](#files-imported-from-elsewhere) by itself.

### A Mac and a PC in one project

Resolve keeps one path for the cache and one for the stills. Whatever it is, it exists on one system only. When Banc opens a project that holds a folder of another system:

| Folder | Someone else has the project open, or nobody can tell | Nobody else has it open |
|---|---|---|
| Stills | left alone | left alone |
| Cache | left alone | moved to this workstation |

Replacing the stills folder could empty the gallery. The cache is only computed again, and the files of the other system stay on its disk. The window says what was left alone.

**What this does not solve.** The first system to open a project keeps its stills. On the other one, the gallery may show no image, and new stills may be refused. While a Mac and a PC work at the same time, the second one may have no render cache. A folder of the same system that someone chose by hand is replaced by Banc's, as before. Two people who open the project outside Banc change nothing. How Resolve behaves with a folder that does not exist is not confirmed: the `foreign_folder` check only tells whether it keeps the path as written.

## Files imported from elsewhere

Someone drags a file from Downloads into Resolve. For the others, the clip is offline. Consolidation copies the file into the project, publishes it, and points the clip at the copy. Nobody clicks. The first file is only ever read.

### When, and which project

- Only while Resolve is open, on a project of the team's library that Banc linked to a folder of this workstation, by Resolve's identifier. A project of a local library, another project with the same name and a restored version are never looked at.
- The new clips come with the one observation of Resolve a minute (`banc_session::presence`). A list of the clips already seen stays in memory until Resolve closes, so only new clips are read. The clips follow one observation after the project was first seen open, 1,000 a minute at most.
- `banc-session` decides (`banc_session::consolidation`). `banc-agent project consolidate` copies and publishes, as the user, with the lock of the synchronization and the one of the card copies. A long copy runs beside the observations, one at a time.
- A second call to Resolve is made only when a clip is ready to be replaced.
- While Resolve renders, nothing is looked for nor replaced. It goes on at the first observation after the render.
- While Banc [imports rushes or makes proxies](ingest.md#into-resolve), nothing is followed. The new clips come at the next observation. The rushes are in the project's folder, so they are not copied.

### Which file goes where

| Extension | Folder |
|---|---|
| Sound: `wav`, `mp3`, `aif`, `flac`, `m4a`... | `02_AUDIO/`, never in `MUSIC`, `VOICE` or `SFX`: a file alone does not say which |
| Still images: `png`, `jpg`, `psd`, `tif`, `exr`, `svg`... | `03_GRAPHICS/` |
| Video: `mov`, `mp4`, `mxf`, `mkv`, `webm`... | `04_VIDEOS/` |
| Camera formats (`braw`, `r3d`, `ari`, `dng`...), a video in the folders of a card or with a camera's description beside it | nowhere: listed. "Adding rushes" copies the whole card |
| Anything else | nowhere: listed |

The full lists are in `banc_agent::project::consolidate`. Also left in place and listed: image sequences, folders and devices, and clips that have a proxy or synchronized sound. Timelines, compound and Fusion clips and generators have no file: they are counted. A clip whose file is not on this workstation is counted too: the person who imported it has the file, and their workstation does the work.

A file in the folder of **another project** of the Banc volume is treated like any file from elsewhere, and copied: a colleague may not have that other project. A file of this project, in the form of any system or through a link, is left alone.

### The copy

1. A file written to less than a minute ago, or that changes, waits.
2. It is copied under a temporary name in `.banc/consolidation/`, hashed, read back from the disk and compared. If the source changed meanwhile, the copy is dropped.
3. It gets its name, without ever taking the place of a file. If the project, here or on the server, has the same name with the same content, that file is used. With other content, the new one is called `theme 2.wav`. Names that differ by case or by the way an accent is written are the same name. Characters that one of the three systems refuses become `_`.
4. A synchronization publishes it. Only then is the clip replaced.

A file is copied without asking up to 5 GB, or the limit that the admin set in the manifest (`limits.consolidation_ask_above_gb`, 0 to always ask). The limit counts everything that arrives in the same minute, smallest files first. Above it, the window asks. The answer goes by the path of the file, and a refusal is remembered.

### The replacement

`Bridge::replace` checks the library and the project again inside the call that replaces, then compares every timeline before and after. See [the bridge](resolve-bridge.md#replacing-the-file-of-a-clip).

| What happens | What Banc does |
|---|---|
| All as before | The clip is done |
| Resolve refuses, as in a bin that a colleague holds, or does not answer | Tries again after 1, 2, 4... minutes, an hour at most. The file is already published, and is not copied again |
| Something moved | The clip goes back to its first file, and that is checked too. No clip is replaced any more on this workstation until a person says "J'ai vérifié, reprendre", or until Resolve changes version. The window shows which clip |
| Nobody saw the end of the call | If the clip has its new file afterwards, it was never compared: same stop, and the window asks to look at it |

The checkbox in the window turns replacement off on this workstation, for every project. Copies and publication go on.

Banc does not save the project. If it is closed without being saved, the clip has its first file again at the next opening, and Banc replaces it again, without a new copy. The same happens to a clip that a person pointed back at its first file by hand: turn replacement off to keep it there.

### What a cut leaves

| Cut during | What is left | At the next pass |
|---|---|---|
| The copy | A temporary file in `.banc/` | It is written over |
| Between the name and the record | The copy under its name | Found again by its name and content |
| The publication | The copy, recorded | Published by any synchronization |
| Between publication and replacement | The clip on its first file | Replaced, no new copy |
| The replacement | A clip on one file or the other, and its identifier in `trying` | On the first file: replaced. On the new one: stop, and a person looks |

`.banc/consolidation/` holds `copies.json` (where each source went, written by the agent program), `state.json` (what is left to do, written by the session helper) and `answers.json` (what people answered). A damaged one starts again from nothing: files are recognized by their content. The setting and the stop are in `consolidation.json`, in the user's Banc folder. If it cannot be read, nothing is replaced.

### Not solved

- macOS may ask the person, once, to let Banc read Downloads, Desktop or an external disk. Without that, the file is listed as unreadable.
- Files that arrive a few at a time each stay under the limit, even if their total does not.

## A project begun without Banc

"Ajouter un projet existant" in the window, or `banc import <project> <file.drp>`. The person exports the project from Resolve and gives the `.drp` and a name. That is the only way in: Banc [does not look](resolve-bridge.md#shared-database-only) at the projects of a local library, and a `.drp` serves one of any library.

Banc works on a copy, and only reads the first project's files. It frees and deletes nothing: the workstation keeps its files where they were, and a copy of them in the Banc volume. The others and the depot get theirs like any file of a project.

### The project

`banc-session existing` (`open/existing.rs`) does this, before it touches any file:

1. The `.drp` is read. A damaged zip is refused, and so is one from a later `major.minor` of Resolve than the one here (`DbAppVer` in its `project.xml`). A file of another shape is left to Resolve.
2. The shared library is reached, with the same steps and the same refusals as [opening a project](#opening-in-resolve). Nothing is created for a workstation that cannot go on.
3. The project of the team is created. A name that exists is refused: Banc never brings a project into another one. `existing.json`, in the user's Banc folder, says which projects this workstation was creating, so that a cut here is not taken for someone else's.
4. The `.drp` is kept in `.banc/existing/project.drp`, then imported under the provisional name and linked by Resolve's identifier, with the [turn that the server gives](#two-people-at-once). Its settings stay as they are, except the folders that Banc sets at each opening.

### The plan

Banc reads the whole Media Pool (`Bridge::media`), not one timeline, and shows what it will do. Nothing is copied before a person agrees. Several clips on one file make one copy.

| File | Where it goes |
|---|---|
| In a camera card (`AVCHD`, `DCIM`, `PRIVATE`, `CONTENTS`, `XDROOT`, `.RDC`...), or a camera format | `01_RUSHES/D01/CAM_REPRISE/CARD_01`, through [the copy of a card](ingest.md#the-copy). The whole card, with its structure. A camera file that is in no card goes with the others of its folder that the project uses, and with their descriptions |
| Video in another folder | `04_VIDEOS/`, or the rushes if the person checks this folder. Checked at first when its name starts with "rush" |
| Sound, still image | `02_AUDIO/`, `03_GRAPHICS/`, by [the rules of the consolidation](#which-file-goes-where) |
| Image sequence | Copied whole, and listed: Resolve is not known to replace one well, so the person relinks it |
| Proxy | `Proxy/` beside its original, only if Resolve finds the same length, frame rate and start in both. Otherwise left out, and counted |
| Clip with synchronized sound | Its files are copied, and it is listed: replacing its file could drop the sound |
| Compound, multicam and Fusion clip | Named: Resolve tells nothing of what it holds. The clips it was made from are in the Media Pool |
| Unknown type, impossible name, sequence with a hole, rush of another project | Left out and listed, with the reason |

These cards are not in the list of "Copier une carte", and Banc never says that one of them can be formatted.

**Missing files.** They are listed with the path that Resolve expects, and the person gives a folder to look in. The same name is not enough. Resolve reads each candidate (`Bridge::compare`), and it is found when the length, the frame rate, the start and the size of the image are the same. A sound, a still, a sequence, or two candidates with different contents are a doubt: Banc shows them, and only takes the one that a person picks. The same name with other values is said, and never taken. Files on an external or a network disk are not missing.

### The copy and the clips

1. Files are copied, verified and published by the programs of the cards and of the consolidation. The disk must have room for all of it before the first one.
2. Then the clips are pointed at their copies by [`Bridge::replace`](resolve-bridge.md#replacing-the-file-of-a-clip), and never before their file is published. Clips whose first file is offline come last, in calls of their own.
3. A version of the project is made.

The safety stop is the one of the consolidation, both ways. After a difference, no clip is replaced any more on this workstation, and the project still works there, on its first files. The window says how many clips are left. "J'ai vérifié, reprendre", then "Reprendre", goes on.

**The checkbox "Faire pointer les plans vers les copies"** means here what it means everywhere on this workstation: files are copied and published, and no clip is touched. One switch does not get two meanings. The plan says so before the person agrees, and the project stays marked as not finished, because the others would see its clips offline.

The background consolidation leaves the project alone until the first pass has ended. Afterwards it ignores the files that have their copy, and follows the new ones as usual.

### What a cut leaves

`.banc/existing/state.json` has the stage, the choice of the person and what Resolve said of each file. The same command goes on from there. The window shows "Reprendre" in the project, and `banc import <project>` does the same.

| Cut during | At the next pass |
|---|---|
| The creation of the project | The project created here is found again, by `existing.json` |
| The import of the `.drp` | A project with the provisional name is that one: opened, not imported again |
| Between the import and the link | The same project is linked. If a colleague linked theirs first, theirs is used, and the name of ours is shown |
| The plan | It is made again. Nothing was copied |
| The copies | The same card goes on in the same folder, and a file already there is recognized |
| The replacement | A clip on its first file is replaced. One on its new file was never compared: same stop as the consolidation, and a person looks |

### Not covered

- Picking a project that is already in the shared library. Resolve only tells the identifier of the project it has open, so a list could not say for sure which ones Banc already has. Export it to a `.drp`.
- The files that a Fusion composition loads by itself, and those inside a compound clip that are not in the Media Pool. The compound clips are named for this reason.
- LUTs, fonts and plugins of the first workstation: they go in the [packages](workstation.md#packages-installed-without-banc) of the team.

## Renders made in Resolve

Someone renders in Resolve, to any folder. When the render ends, Banc copies the file to `05_EXPORTS/`, publishes it with its timeline, author and date, and **Exports** lists it under the project, in the window and in the web admin. Nobody clicks. Banc only reads the render queue: it never adds, starts, stops, changes or deletes a job.

### When, and which project

- Like [consolidation](#files-imported-from-elsewhere): only while Resolve is open, on a project of the team's library that is linked to a folder of this workstation by Resolve's identifier.
- The queue comes with the one observation of Resolve a minute. One call lists it, then one call per job that is not known to be over, 200 at most, the latest ones first.
- `banc-session` decides (`banc_session::renders`). `banc-agent project export` copies and publishes, as the user, with the code and the locks of consolidation. A long copy runs beside the observations.
- During a render, the queue of the project told before it is still followed. That of a project that nobody could place yet is read after the end, and what ended since that render was first seen is not taken for an old one.

### Which render is published

**Finished** means 100%, no error, and a file. The text of the status is translated and never read. The size and date are noted when the end is seen, a file touched in the last minute waits, and one that changes during the copy is dropped and tried again.

| The job | What Banc does |
|---|---|
| Seen in the queue before its end, then finished | Published |
| Already finished the first time Banc sees it | Published if its file was written since the last look at this project (10 minutes of margin) and less than 7 days ago. Otherwise it is an old one: listed, never copied. At the very first look at a project, every finished job is an old one |
| Cancelled, failed, waiting, started again | Not published. Its file is left alone, even in `05_EXPORTS/` |
| Gone from the queue before Banc saw its end | Nothing proves that the file is whole. Listed, not published, for as long as that file is there unchanged |
| The queue did not answer | Nothing is concluded: the last known state stays |
| Several files: clips one by one, sound apart | Listed, none copied |
| An image sequence | Listed, not copied |
| Output in a `Proxy` folder of the Banc volume | Ignored: proxies [have their own path](ingest.md#into-resolve). It still pauses the uploads |
| A job that Banc added for its proxies, known by the name of its timeline | Ignored, even the one that never starts and holds the settings of the person, with their folder |

**From proxies.** A timeline can use clips [still on their proxies](ingest.md#clips-on-their-proxies), and Resolve renders them without a word. Banc counts them when the render starts, tells the person by a notification, soon enough to stop it, and publishes the count with the export (`project_file_revisions.on_proxies`). **Exports** shows it, in the window and in the web admin.

Resolve names one file per job. Banc finds the others in the same folder: same extension, or sound, written since the start of the render, and not the file of another job. A file that another program writes there meanwhile makes it "several": it is listed, and a person copies it. To publish what Banc leaves, put it in `05_EXPORTS/` by hand.

**Resolve closed right after a render.** If the end was seen, the file goes at once. If not, its file waits, and the queue tells at the next opening of the project.

### Where it goes

| The file is | Result |
|---|---|
| Outside the project | A verified copy in `05_EXPORTS/`, by [the same steps](#the-copy) as consolidation. The source is only read. Same name and content: that file is used. Same name, other content: `film 2.mov` |
| In `05_EXPORTS/` | Published where it is, without a copy |
| In `05_EXPORTS/`, written over a published export | The new one is renamed `film 2.mov`. A published export never changes, and the first content comes back on request |
| Elsewhere in the project, `04_VIDEOS/` for instance | Goes to the team like any file there |

The same file rendered again to the same path is therefore always a new name, never a new revision: someone may have sent the first one to a client. The size limit of consolidation does not apply, because the person asked for this file by rendering it. Without enough free space, it waits and the window says so.

### What a cut leaves

| Cut during | What is left | At the next pass |
|---|---|---|
| The copy | A temporary file in `.banc/` | It is written over |
| Between the name and the record | The copy under its name | Found again by its name and content, no second copy |
| Between the record and the publication | The copy, recorded with its timeline | Published with it by any synchronization |
| Between the record and the renaming, in `05_EXPORTS/` | The file under its first name | Renamed to the name recorded |
| After the publication, before `state.json` | The job still waiting | Asked again, found published |

`.banc/renders/` holds `state.json` (the jobs) and `unfinished.json` (the files that no synchronization may publish, written first). `.banc/consolidation/exports.json` holds where each file went. The timeline goes to the server in an optional field of the commit. An older server ignores it: the export is published without its timeline. `banc-session renders "Film"` prints what the team does not have, and why.

### The pause of the uploads

While Resolve renders, any job, this workstation sends no file to the others. See [peer files](peer-files.md#pause-during-a-render).

### Not solved

- A render started and stopped by hand in `05_EXPORTS/` between two observations, then deleted from the queue, is a file like any other: it is published after 3 minutes.
- Two workstations do not know of each other's queue: each publishes its own renders.
- A project of a local library, or never synchronized here, is not followed. Neither is anything with a server older than presence (5.4).

## Comments of an export in the timeline

What people said of [an export shown by a link](server.md#links-to-watch-an-export) comes into Resolve: a marker for each comment, a picture for each drawing. **Commentaires dans la timeline**, in the tab **Exports** of the window, or `banc review <project>` (`banc_session::review`). Only on a click, on the timeline open in Resolve, for a project of the shared library.

It first looks and changes nothing: how many comments and drawings would be added, how many are there already. The second click adds them, only if the timeline open is still the one that was shown (`other_timeline` otherwise).

### Which export, and where

Banc proposes the newest commented export whose timeline has the name of the open one. Otherwise the person chooses in the list. The comments of a link that ended are there too: the work goes on after it.

A comment has a frame of the export. Its frame in the timeline is that one, plus the start time code of the export, less the start time code of the timeline.

| Situation | What Banc does |
|---|---|
| Other frame rate than the timeline, or Resolve does not give it | Refuses |
| No start time code in the file, or drop frame on one side only | Asks: the start of the timeline, or a time code |
| Other name, or other length | Warns, before anything is added |
| A version of the project was published after the export | Warns, with the number of the version that the export came from |
| Comment that falls outside of the timeline | Counted, not added |

These are warnings, because Banc cannot tell what moved: only the name of the timeline and the date of the export are known. If shots moved, a comment is beside its shot.

### The markers

Red while there is something to do, green once the comment is marked as done. The name is that of who wrote. The note holds the text, then the answers, each after its name. It is cut at 2,000 characters, without control characters. A frame that has a marker already is left alone: the next free one within a second is used.

The custom data is `banc-review:<comment>:<digest>`. The digest is that of the color, the name and the note as Banc wrote them. So a new answer or a "done" replaces the marker of Banc, and one that a person changed is never touched again.

What a stranger typed is a value in the JSON that the script reads, and an argument of `AddMarker`. It is never part of a command nor of a script.

### The drawings

A drawing is a transparent PNG of the size of the timeline, made on the workstation from the strokes with the shapes, colors and thickness of the page (`banc_session::review::picture`). It lasts two seconds, or until the next drawing. It goes on a video track named `Banc review`, above the others. Drawings at the same moment take one track each, four at most.

**The file** is `03_GRAPHICS/Banc review/comment-<number>-<width>x<height>.png` in the project. It is published like any other: the other workstations get it with the next synchronization, a few minutes later, and until then see a missing file on that track. It is in the final version of an archived project, and goes when the content is erased. The PNG has the same bytes on every machine (a test holds its hash), so two people who add the same comments do not make two versions of a file.

**Without the picture**, the note ends with the address of the page on this comment (`/review/#team-<link>/<comment>`), for an admin who is signed in. This happens when Resolve does not take the picture, or when the export has not the shape of the timeline, since the drawing would be in the wrong place.

### Nothing else moves

The script reads all the tracks and markers that are not Banc's before and after, as [the consolidation](#the-replacement) does. After a difference, it takes the pictures away and compares again: `timeline_undone` if the timeline is as before, `timeline_changed` if not, and the window says what to do.

- **A timeline held by someone else** takes no marker. Banc says so, and does not force.
- **Twice** adds what is new and nothing twice. The markers and pictures are read in the timeline itself, so it does not matter which machine added them.
- **Retirer ce que Banc a ajouté** takes away the markers with this custom data, the pictures of these files, and their track once it is empty. A clip that someone put on that track stays, with the track. So does a picture that someone put on a track of theirs. The files stay in the folder of the project: Banc does not delete what is published.

### With the rest

| | |
|---|---|
| Renders of [the queue](render-queue.md#doing-a-job) | The track is turned off in the temporary project. If it cannot be, there is no render |
| Render started by hand | The track shows. Banc says so after an addition, and once per render when it sees it start: nobody can stop the render for the person |
| [Consolidation](#files-imported-from-elsewhere) | The pictures are in the folder of the project, so there is nothing to move. The lock of the bridge keeps an addition out of its comparison |
| [Import of the files](ingest.md#the-import) | Skips these pictures: they have their own bin, and come on a click only |
| [Originals of a timeline](#originals-of-a-timeline) | Do not count them |
| Archived project | It can be looked at, and nothing can be added |

### Not solved

- Nothing of this has run on a real Resolve: the check `review` of [the self-test](resolve-bridge.md#the-self-test) tries it.
- A comment removed on the page stays in the timeline until everything is taken away and added again.
- A render seen at the once-a-minute look only: a very short one can end before the warning.

## Versions

The server keeps numbered versions of a project: exported `.drp` files, to render, restore or archive it. **Versions**, under each project of the window, lists them, makes one, and restores one.

```sh
banc-session versions "Film"
banc-session versions --publish --comment "Approved" "Film"
banc-session versions --restore 3 "Film"
```

### When one is made

- **A project closes in Resolve.** The session helper notices it at its [observation of the minute](resolve-bridge.md#the-background-observation), exports the project, and leaves alone the one that is open now.
- **Someone asks in the window.** The project may be open: Resolve saves it first. Resolve must be open, on the team's library.
- **Resolve renders.** Nothing is exported, and nothing counts as closed. The version follows the end of the render.
- **Resolve closed with the project.** Nothing can be exported any more. `.banc/versions/state.json` remembers it, the window says so, and the export happens the next time Resolve is open on the library.

Only a project opened once with **Ouvrir dans Resolve** on this workstation gets versions from it: that is how Banc knows its identifier. One opened by hand for less than a minute, between two observations, may go unnoticed.

### Nothing changed

Resolve never writes the same `.drp` twice, even for a closed project that nobody opened: new identifiers for the thumbnails and the presets, dates in the caches, another order of some lines. This was measured with 21.1 on Windows. But `project.xml` also holds the date of the last save (`LastModTimeInSecs`), and a number that goes up at each save (`DbSavedTime`). Opening and closing without saving moves neither. Saving moves both, even without a change.

A closed project gets no version if its export and the newest version hold the same saved state (`banc_session::exports`), which means that all of this is the same:

- the list of the files in the `.drp`;
- the timelines, byte for byte, except the identifier of the thumbnail;
- the readable text of the project, whatever its order, with the date and the number of the last save;
- the readable text of the bins, except the identifiers of the presets;
- every other file, byte for byte.

Of the project and its bins, only the blobs that Resolve dates by itself are left out: `FieldsBlob`, `Body`, `RenderCacheBA` and `AuxRenderCacheBA`. Something changed there moves the date and the number. In doubt the answer is "different", which costs a version and loses nothing: an export without a date or a number is like no other, unless every byte of its files is the same. Never add to what is left out without a measurement.

An export of an open project can hold a change that is not saved yet, with the date and the number of the save before. So this comparison never counts alone:

- it only skips a version that Banc makes by itself, once Resolve has closed the project: nothing is left to save;
- a project opened again meanwhile is exported and compared again when it closes;
- a version that someone asks for is only skipped if every byte is the same;
- Banc always compares with a published version, never with an export that it skipped, so small differences do not add up;
- the server does not hear that this version is [the final one](#the-final-version). At worst the admin is asked for one more before archiving.

| | Measured |
|---|---|
| Windows, 21.1, project closed: 256 exports of one state, and exports before and after an opening without a change | the same |
| Windows, 21.1: exports after a change, or a save without a change | different |
| Mac, 21.0.4, open in collaboration: exports after a saved change, or a save without a change | different |
| Mac, 21.0.4, open: a marker exported at once, before Resolve saved it | **the same**; different 30 seconds later |

**Not measured**: that a change saved by a colleague shows in the export of a workstation where the project is closed. If it did not, nothing would be missed: the colleague's own workstation makes its version when they close the project.

Banc compares with the newest version of the team, fetched if this workstation did not make it. If it cannot be had, the project counts as changed. Someone who saves without changing anything still makes a version. To keep the list short, an automatic version waits until the newest one, whoever made it, is 15 minutes old. It is held, not dropped, then exported again before it goes, so that an old state does not become the newest version. When Resolve closes, what is held goes at once. Two people who close the project together therefore make one version, or two at worst.

A version that someone asks for does not wait. Without a comment, it is not made if nothing changed.

### A cut network

An export stays in `.banc/versions/` until the server has given it a number. The helper tries again every minute while Resolve is open. The number it started from is written down before the first attempt, so the same request goes again and the server does not count it twice.

### Restoring

The `.drp` is fetched, checked against its BLAKE3 hash, then imported in the team's library as `Film (version 3)`, or `Film (version 3) 2` if that name is taken. The result is read back. Banc does nothing if Resolve is on another library, never replaces a project, does not open the restored one, and does not link it to the project of Banc: **Ouvrir dans Resolve** still opens the current one.

**Not confirmed**: that Resolve gives the restored project another identifier. If it kept the first one, Banc still makes no version of a project named like a restored one, but could show it as the team's project (`new_id` in `bridge-check`). Media are found by their paths, the same on every machine through the Mapped Mount. Whether the proxies stay linked has only been assumed.

### On the server

The messages are in `banc_proto::project`, the rules in `banc_server::versions`.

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

## Archiving a project

**Archiver…**, in the web admin, puts a finished project away. Everything stays at the depot, the workstations can free their disk, and **Rouvrir** brings it all back. It needs no signature, since nothing is deleted.

### Before it is archived

The server looks at every content of the project: current files, old revisions, retired files and versions.

| What it finds | What happens |
|---|---|
| A content that a workstation has and the depot does not | Wait. The page names the files |
| A current file that no machine has | Find it, or retire it first |
| An old revision, a retired file or a version that no machine has | The admin ticks that the archive goes without it |
| Clips [still on their proxies](ingest.md#clips-on-their-proxies) in Resolve | The admin ticks that the archive goes with them as they are. One more than what they read: asked again |
| A render of the project in progress | Wait, or cancel it |
| Someone has it open in Resolve | Wait until they close it |
| Renders in the queue | [Cancelled](render-queue.md#when-something-goes-wrong) with the archive. The page says how many |
| A workstation that is off and holds files of the project | Its name is shown. See [late work](#late-work) |

"The depot has it" comes from the catalog here. Nothing is deleted on that word: [freeing](#freeing-space) asks the depot for a live proof of each file.

### The final version

The archive keeps the project of Resolve as its last [version](#versions). The server cannot make one, and never asks a workstation to: a person closes the project, or presses **Garder une version maintenant**.

A workstation that exports the project and finds it equal to the newest version, or that has just published it, tells the server (`VersionMatches`). It counts until somebody opens the project again. So no other version is asked for if the last one is right. If nobody can tell, or if there is no version at all, the page says how to make one, and the admin may tick that they archive without it. A project never opened in Resolve needs none.

### What an archived project refuses

| Refused | Still works |
|---|---|
| Publishing, restoring and retiring files | The lists, the history and the exports |
| New versions | Reading versions, and restoring one as a new project of Resolve |
| Opening it from Banc, adding rushes, consolidation, renders | Freeing the space of this workstation |

A workstation that never had the project fetches nothing. The window shows archived projects apart. A person who opens the project from Resolve itself is not prevented: Banc cannot lock Resolve. What they do there stays in the shared library and is not in the archive until the project is reopened.

An agent older than this gets a refusal it does not know, and publishes nothing. Its files stay where they are.

### Late work

A workstation that was off may come back with files that nobody has. They are not published, not deleted and not freed: freeing only takes what the depot proves. The synchronization names each one ("n'est que sur ce poste"), and they leave as usual once the project is reopened. A version made there waits in `.banc/versions/` in the same way.

### Freeing the workstations

The window of each workstation that has the project offers to [free it](#freeing-space), by the same code and with the same proofs. By default, a person clicks.

**By itself, if the admin signed it.** In the web admin, **Logiciels**, then **Projets archivés sur les postes**, one box lets every workstation do it without a click. It is part of the signed manifest (`Limits::free_archived`), and takes effect once published from the window. **Archiver…** says which of the two will happen.

- The next synchronization of an archived project chooses ["Rien"](#what-a-workstation-keeps) here, then follows it like any other choice: the same code, the same proofs, the same files that stay and are named. A project open in Resolve waits until it is closed. A workstation that was off does it when it comes back.
- **Why the signed manifest.** The server says which project is archived, so it could empty the workstations on its own word. It may not, unless the admin key allowed that effect once. Even then a file only goes when a depot proves that it has it, and comes back with a click. An older agent ignores the new field, and keeps offering the click: nothing is misread, so a message of its own was not needed.
- A project reopened stays away from the workstations that let it go, until someone there comes back to it.

Only what the depot proves goes, and the depot then holds the archive alone: the web admin and the window say so.

### Reopening

**Rouvrir** makes it a project like the others. A workstation, even a new one, gets the light files by synchronizing and the originals on request. If its project is still in the shared library, **Ouvrir dans Resolve** opens it. If it was deleted there, click "Supprimé dans Resolve ?" in the web admin: the next opening imports the newest version instead of making an empty project. It gets the name of the project and the folders of the workstation. The template is not applied again, because the version has its own settings. The import has a provisional name until it is finished, so an opening cut short takes it up again. If the version cannot be received or imported, the opening stops and says so. It never makes an empty project instead.

### Deleting the content of an archived project

A separate action, for good, by the admin alone. The button of the web admin opens the window (`banc://erase`, which carries nothing), since the window holds the admin key. The admin chooses the project, reads how many contents and how much would go, and types the name of its folder. The window signs the list it holds.

- A content that another project uses, even in an old revision or a version, stays everywhere: server, cache and depot. The window says how many stay.
- The window refuses if a project synchronized on this workstation uses a file of the list (`erase_used_here`). The server would then be wrong, or lying. A project that was not synchronized for a while can cause it too, and so can the folder left by another erased project.
- The [depot](peer-files.md#erasing-on-the-depot) and the cache of the VPS delete theirs. A depot that is off does it when it comes back, and the web admin names it until then.
- Workstations delete nothing. A folder that is left there is the person's to delete.
- The project of Resolve in the shared library is not touched. Delete it in Resolve.
- The project stays in the list, without content, and its name stays taken. It cannot be reopened.

There is no trash and no delay: archiving is the step that can be undone.

## Space on the disk

A project takes its own size plus less than 1%: the service [holds the files in place](peer-files.md#files-held-in-place). A file being received takes twice its size until it is in place.

- **Copies made by an older version** go at the first synchronization, one by one, each after its project file was read again and verified. That synchronization reads the whole project once. A copy whose project file is damaged or missing stays.
- **A revision replaced by a newer one** is copied first when no connected depot holds it, so that the history stays complete. That copy stays: freeing space only removes the copy of the file it frees.
- **A file you overwrite yourself** has no second copy here. If neither the depot nor another workstation had fetched it, the previous content is gone.
- **A file with another hard link** costs a private copy.

### What a workstation keeps

Under the name of a project, **Sur ce poste** holds one choice per project and per workstation. Banc follows it without another click.

| Choice | Here | `project::Keep` |
|---|---|---|
| **Tout** | Every file, with those that come later | `everything` |
| **Proxys seulement** | Proxies and media. The rushes and exports wait for a request. The default, as before this choice existed | `proxies` |
| **Rien** | Nothing, and nothing comes | `nothing` |

Going down [frees](#freeing-space) what the new choice does not want. Going up fetches. In a terminal: `banc keep <project> nothing`, or `banc-agent project keep <project> nothing`, which writes the choice and synchronizes. The window shows the size before, and says when the depot may become the only copy.

- **Where it is.** `.banc/keep.json` holds the choice and a number, another one each time somebody chooses, even the same thing. The index holds the number last followed. A file that cannot be read is no choice, and frees nothing. Neither the server nor the team knows the choice.
- **What it takes**, by pure functions in `banc_agent::project::keep`: what a class wants, what goes, what comes, whether the disk has room.
- **Under "Proxys seulement"** only the rushes and exports that were here at the moment of the choice go. A card copied later stays, and so does what someone fetched: otherwise the next synchronization would take it back. Choosing it again (**Les supprimer d'ici**) frees those too.
- **Under "Rien"** everything goes, also what lands later, except a file that a person or a render asked for, which stays 24 hours. Copying a card or dropping files is refused (`project_offloaded`), and so is `--originals`. A file added by hand to the folder is published, then goes. **Ouvrir dans Resolve** opens nothing, and offers to come back with **Proxys seulement** or **Tout**. The project in the shared library is not touched.
- **An archived project** accepts "Rien" only.
- **A choice during a run.** The choice is written without waiting for the lock of the project. The run in progress sees it within a second, stops, and starts again with the last one. The command that wrote it waits for the lock, so there is always a run after the last choice.
- **The disk is never filled.** A rush or an export starts only if a tenth of the disk, 50 GB at most, stays free after it. For proxies and media, 2% and 2 GB at most: without them nobody can edit. The files that find no room are counted in the report (`left_out`), and the next synchronization tries again. Proxies and media go first.

**A camera assistant** receives nothing unasked: the disk is for the cards. Unless someone chose **Tout** there, a synchronization sends what was copied here and brings nothing (`keep::brings`). The role comes unsigned, so it frees nothing either: what is here stays until a person [frees it](#freeing-space).

### Freeing space

Only a choice made by a person frees files, by the setting above or by `banc free`, which shows a list and deletes that list. A file goes only if all of this is true. In doubt, it stays, and is named with the reason.

1. It is published, and still has the size, date and content of the current revision. A file changed, in conflict, retired, never published, empty, touched in the last minute, reached through a link or known under a second name stays. What was not published yet is published first.
2. **A depot proves now that it holds this content**, as for [a card](ingest.md#two-verified-copies). What the server believes is not enough. No depot, a depot that is off or too old, or a late answer: it stays.
3. It is not part of a card that does not have its [two verified copies](ingest.md#two-verified-copies) yet.
4. Resolve does not have the project open here. The answer comes from [the observation](#several-people-in-one-project) already made once a minute, never from a new call. Resolve open and no answer: refused.
5. No other synchronization, no copy of a card and no other freeing runs in this project. They share one lock.

**The depot alone is enough**, also for a rush (decided 2026-12-26). It may then hold the only copy: the window says so before, and counts those files after (`alone`). The rule about formatting a card did not change: once its files left the last workstation, the card has one copy and is not "safe" any more (`freed`). The server writes down that the last workstation gave the file up on purpose, so the web admin [tells it without an alert](server.md#can-something-be-lost-today).

**Two workstations at the same moment.** The server withdraws a workstation from the locations of the content in one transaction, and only if a depot that just proved it still counts: not revoked, not said to have lost it. Both succeed, and the depot remains. The server only answers. It never asks a workstation to delete.

The synchronization and `banc-agent project free` run as the user, one file at a time. The service never deletes a project file. What a cut leaves after each step:

| Step | If everything stops just after |
|---|---|
| 1. `keep.json` has the new choice | All files are here. The next synchronization follows the choice |
| 2. The index has the number of the choice, and the list of what has to go | The same |
| 3. The index marks the next files as freed | All files are here. The next synchronization takes the marks off the files it finds, and goes on with the list |
| 4. A file is opened, following no link, read again and compared with the current revision | The same |
| 5. The service asks for fresh proofs, puts the file's record aside, has the server withdraw this machine, then drops its private copy | The file is here, but no longer offered to the team. The next synchronization announces it again, then frees it |
| 6. The same file, still with the same size and date, is deleted | The file is absent with its mark, as intended |
| 7. The folders left empty are removed | Some stay. With "Rien", the next synchronization removes them |

If the server's answer is lost in step 5, the file stays. A depot that goes away in the middle keeps every file left.

**Empty folders** go with their files: those that held a freed file, and with "Rien" those that Banc makes in every project, `MUSIC`, `VOICE` and `SFX` before the `02_AUDIO` that holds them. `.DS_Store`, `Thumbs.db` and `desktop.ini` do not keep a folder alive. Anything else does, even hidden, and links are never followed. `.banc` stays: it holds the choice.

**A freed file is absent on purpose.** The mark is in `.banc/index.json`. Nobody else loses the file, and nothing fetches it again before a choice that wants it, not even for a newer revision. [The originals of a timeline](#originals-of-a-timeline) bring back the ones it needs. After `banc free`, which leaves the choice as it is:

- **Opening the project** says first how many automatic files are missing, and offers to fetch them or to open without them.
- **The index was lost**: the proxies and media come back by themselves, unless the choice is "Rien".
- **An older server** still wants a second copy of a rush, and keeps it here (`contested`). An even older one does not know the request, so nothing can be freed.
- **An older agent** put back on the workstation does not know the choice, and fetches the proxies again.

**When it is offered.** Under 10% of free space on the disk of the volume, or when a project was not opened on this workstation for 30 days. The window measures the space when it loads and after a piece of work, never at rest. The last opening is the date of `.banc/opened`, written at most once a day by an opening from Banc or by the observation of Resolve. The first synchronization with this version creates it.

Limits:

- **The click takes two seconds, the deletion longer.** Each file is read again in full before it goes, so a project of 500 GB takes as long as reading 500 GB. It goes on when the window closes.
- The observation of Resolve can be a minute old. A project opened by hand within that minute is not seen.
- On Linux and macOS, an instant remains between the last check of a file and its deletion. Windows holds the file closed to writers.
- The same content at two paths of a project: freeing one also withdraws the other, until the next synchronization announces it again.
- The proof covers the size and the last 16 KiB on the other machine, not a new read of the whole file.
- The 30 days cannot be changed yet.
- **The deletion has run on Linux, and on Windows in CI** (read-only files, files open elsewhere, junctions). The macOS code is the one of Linux, and its tests run in the full CI. Never on a real workstation.

## The Banc volume

| OS | What the service does |
|---|---|
| macOS | Adds the APFS volume `Banc` to the container of the chosen disk, then turns ownership off so that an account without administrator rights can write. Mounts it if it exists but is unmounted. |
| Windows | Creates `Banc` at the root of the chosen disk and gives it the letter `B:`, at once and at every startup. |
| Linux | On the system disk, creates the folder `/Volumes/Banc`. On another disk, creates `Banc` at its root and makes `/Volumes/Banc` a link to it. A mount or a link made beforehand is used as is. |

Something else at that place is reported and left alone, and so is a folder `Banc` with files in it at the root of the chosen disk. The commands come from prototype P1. **The macOS and Windows code has only been compiled**, never run on a real machine.

### Choice of the disk

The window asks once, before the first synchronization, the first opening or the first card, and only if several disks are usable. The preferred one is already selected: the internal disk with the most free space. Nothing is formatted, resized or erased, and nothing moves a volume that exists: a workstation set up before is not asked.

The window sends back an identifier that the agent listed, never a path. The agent lists the disks again before using it.

| | Usable | Left out |
|---|---|---|
| All | internal and external fixed disks, writable | read-only disks, USB sticks, memory cards, optical discs (made to be taken away), network shares and iSCSI (not local), disk images (a file on another disk), the Banc volume itself |
| macOS | APFS containers | other formats: they cannot hold an APFS volume without being erased. Time Machine disks, the partitions that start and repair the Mac |
| Windows | NTFS and ReFS, with a drive letter | exFAT and FAT: no permissions, and easily damaged when unplugged. Recovery and system partitions, locked disks |
| Linux | mounted ext4, XFS, Btrfs, F2FS | other file systems (ZFS too), partitions mounted under `/boot`, `/var`, `/usr` and the like |

**Without a person**, no disk is chosen: the automatic synchronization never creates the volume, and joining the shared library only does when a single disk is usable. `banc-agent project sync` in a terminal, and an older window, take the preferred disk.

### An unplugged disk

A disk that goes away can leave an empty folder at `/Volumes/Banc`, or give its letter to another disk. So the volume carries an identifier, in the hidden file `.banc-volume` at its root, and the agent keeps that identifier with the disk's own (`volume.json` in its data folder). The disk is known by the UUID of its file system (Linux), of the APFS volume (macOS) or by its volume GUID (Windows), not by a letter, a number or a mount point.

- **Without the right identifier, nothing at this path is the volume.** The agent answers `volume_missing`, creates nothing, and forgets no file it holds. The programs of the user (synchronization, cards, versions, originals of a timeline, Resolve's preferences, the window) check that an identifier is there. They cannot compare it: only the agent does, before each synchronization and each card.
- **The window names the disk** to connect.
- **It recovers by itself**: once the disk is back, the session helper sees the projects again within 30 seconds and synchronizes them if Resolve is open. A new drive letter or mount point is followed at the next status request (every minute from the tray icon, every 5 seconds from the window). On macOS, a disk that someone ejected is only mounted again when a person synchronizes.
- **`.banc-volume` deleted by hand** comes back if the disk is the same.
- **A volume of an older version** gets its identifier when the new agent starts. If it was unplugged at that moment behind an empty mount point that `/etc/fstab` does not name, the empty folder is taken for it.

**A disk lost for good** has no button yet: the workstation keeps waiting for it. As administrator, stop the agent, delete `volume.json` from its data folder, on Windows also the value `B:` of `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\DOS Devices`, then restart the computer. On Linux, also remove the link `/Volumes/Banc`. The next synchronization asks for a disk again and fetches the published files.

## Limits

- The first synchronization of a project on a workstation is started by hand.
- The Mapped Mount, without which a Mac project shows its clips offline on Windows, is set by Banc on macOS and Windows and by hand on Linux. See [Resolve's preferences](resolve-preferences.md).
- No way to move the volume to another disk, no deletion of a project. Renaming one only changes what is shown. Moving a file publishes it at the new path, and the old path comes back.
- Every member of the team sees every project.

# The Resolve bridge

How Banc talks to an open DaVinci Resolve. The code is in `banc_resolve::bridge` (the interface), `banc_resolve::script` (the real bridge), `banc_resolve::fake` (the one of the tests) and `resolve-scripts/`.

The tests use a simulated scripting module, which shows what Banc believes, not what Resolve does. [`resolve-behavior.md`](resolve-behavior.md) keeps what was seen on real machines, by the self-test only so far: the proxies and the render queue have not run on a real Resolve.

## The interface

```rust
pub trait Bridge: Send {
    fn observe(&mut self, watch: &Watch<'_>) -> Result<Observation, BridgeError>;
    fn join(&mut self, library: &Database, how: Join) -> Result<Joining, BridgeError>;
    fn open(&mut self, order: &Order) -> Result<Opening, BridgeError>;
    fn set_up(&mut self, setup: &Setup) -> Result<Settled, BridgeError>;
    fn export(&mut self, export: &Export) -> Result<Exported, BridgeError>;
    fn import(&mut self, import: &Import) -> Result<Imported, BridgeError>;
    fn sources(&mut self, wanted: &Sources) -> Result<Sourced, BridgeError>;
    fn replace(&mut self, order: &Replace) -> Result<Replacing, BridgeError>;
    fn media(&mut self, place: &Place) -> Result<Pool, BridgeError>;
    fn compare(&mut self, order: &Compare) -> Result<Comparing, BridgeError>;
    fn import_rushes(&mut self, order: &ImportRushes) -> Result<Importing, BridgeError>;
    fn rushes(&mut self, place: &Place) -> Result<Listed, BridgeError>;
    fn start_proxy(&mut self, order: &StartProxy) -> Result<Starting, BridgeError>;
    fn follow_proxy(&mut self, order: &FollowProxy) -> Result<Following, BridgeError>;
    fn sweep_proxy(&mut self, order: &SweepProxy) -> Result<Sweeping, BridgeError>;
    fn attach_proxies(&mut self, order: &AttachProxies) -> Result<Attaching, BridgeError>;
    fn link_originals(&mut self, order: &LinkOriginals) -> Result<Linking, BridgeError>;
    fn place_notes(&mut self, order: &PlaceNotes) -> Result<Noting, BridgeError>;
    fn look_at_review(&mut self, place: &Place) -> Result<ReviewLook, BridgeError>;
    fn add_review(&mut self, order: &AddReview) -> Result<Adding, BridgeError>;
    fn remove_review(&mut self, order: &RemoveReview) -> Result<Clearing, BridgeError>;
}
```

`observe` changes nothing in Resolve. In one process, it gives:

| Field | Content | When |
|---|---|---|
| `resolve` | product name (`DaVinci Resolve Studio`) and version | always |
| `database` | the current library: type (`Disk`, `PostgreSql`, `Other`), name, address | always, except [during a render](#while-resolve-renders) |
| `project` | Resolve's identifier and the name | a project is open, and not withheld |
| `project_withheld` | a project of a local database is open, or one that nobody can place during a render | |
| `clips`, `more_clips` | clips not in the index given: identifier, name, path | `Watch::clips` |
| `timeline` | items of the current timeline: track, start, end, source range, clip, path | `Watch::timeline` |
| `renders` | whether Resolve renders, the identifiers of the queue, and for the jobs not known to be over: timeline, file, percentage, whether there is an error, duration. With `Watch::counted`, how many clips of the timeline [are on their proxies](#originals-for-clips-on-their-proxies), read once per job, as soon as it renders | `Watch::renders` |
| `review_shown` | the current timeline, if a track shows [drawings of a review](#comments-of-a-review) | `Watch::renders` |

`renders` is absent if this Resolve does not tell, or in a form that Banc does not know. It is never to be taken for an empty queue. The status text is translated, so the bridge does not pass it on.

One call for everything, rather than one per question, because each call starts a Python process and the budget is one a minute.

### Shared database only

Banc only looks at the projects of the shared database (decided 2026-12-22). For a project of a local database, the script reads neither its name, nor its identifier, nor its clips, and `project_withheld` is true. A database is shared (`Database::is_shared`) when it is a PostgreSQL server at an address other than `127.0.0.1`, `localhost` or `::1`. `127.0.0.2` is Banc's tunnel. Without an address, or with an unknown type, it counts as local. That it is shared does not prove that it is the team's: `Database::is` compares the name and the address.

`Watch::local_projects` lifts this. Only the self-test uses it, for its own temporary project.

### While Resolve renders

[Measured](resolve-behavior.md#during-a-render) on a Mac and a PC: during any render, Resolve does not say which library is open, and neither saves nor imports. The project, its identifier, its timelines and its queue still answer.

- **A render, or a failure.** The library counts as hidden by a render only if `GetCurrentDatabase` gives nothing and `IsRenderingInProgress` is exactly true, in the same look. Without a render, [a dialog waits](#while-a-dialog-waits). A render that starts or ends in the middle makes the script look a second time.
- **What is told.** `Watch::team_project` is the identifier of a project that the caller saw in the team's library before the render. If that one is open, it is described as usual, with `database` at `None`. Any other project is withheld, name and queue included: all that is known is that Resolve renders (`Observation::is_rendering`).
- **What changes something** stops before doing anything: `BridgeError::Rendering`, or `NotStarted` for a render that Banc wants to start.
- **Banc's own renders** are followed, and stopped, by the identifier of their project and the tag of their job. `StopRendering` is the only change made during a render, and only when no job but ours can be running. It gives no answer, and the render ends 0.3 to 0.8 s later: Banc waits for that, up to 10 seconds, then checks the library again before it cleans.

### While a dialog waits

[Measured](resolve-behavior.md#dialogs): a dialog hides the library like a render, but nothing renders. The script asks again for 10 seconds, then gives `BridgeError::DialogOpen`. This is deduced, never seen, so every text says "seems".

- **Banc never answers a dialog.** A person looks at Resolve, answers, and tries again.
- **It is not a failure.** Whoever gets `DialogOpen` tries later: no clip, render, version or replacement counts as refused. The background observation keeps the project it knew.
- **A no is checked.** When a call that changes something gives nothing, the script asks for the library once more: with a dialog open, Resolve refuses everything, and that is no answer.
- **The dialogs that can be foreseen are avoided.** `bridge.timeline_name_is_free` looks at the timelines of the whole project before one is made, and refuses `/` and `:`. A project without a name is never saved.
- **A project open elsewhere** cannot be known before. `LoadProject` never returns, the call ends with `TimedOut`, and the next one gives `DialogOpen`. The window then [says who has the project](projects.md#several-people-in-one-project).

### Adding a job

`AddRenderJob` often gives nothing [for a moment](resolve-behavior.md#adding-a-job) after the settings changed. `rushes.add_job` is the only way to add one. It tries every quarter of a second for 10 seconds, four times what was measured, and compares the queue with the one from before each new try: a job that came in silence is taken, never added twice.

### Starting a render

`rushes.settle` goes between the last change and `StartRendering`: it waits 2 seconds, then saves the project, so that Resolve has nothing left to save as the render starts. It is there for [a save that failed](resolve-behavior.md#a-save-that-fails) on a Mac, and nothing proves yet that it is enough. If Resolve does not save, nothing is rendered.

For a proxy, this saves the open project of the person, who asked for the proxies. Nothing else in Banc's work on the rushes saves it.

### New clips

The caller keeps a `ClipIndex` and records each clip it has taken in charge. A clip received but not recorded, because of a crash or an error, comes back at the next call. The index is not a to-do list: record a clip that must be retried later, and remember the retry elsewhere.

- Resolve has no "what changed" call. The script lists every identifier at each call, and reads the name and path of the new clips only.
- One call gives 1,000 clips at most. `more_clips` says to record them and ask again.
- The index holds one project. Another project, even a copy with the same clip identifiers, starts over.
- A known clip whose path changes is not given again.
- `path` is `None` for a timeline, a compound clip or a generator. An image sequence has a path that names no file.

### Joining a library

`join` looks for a library in Resolve's list (`GetDatabaseList`) and selects it (`SetCurrentDatabase`). It gives nothing about the other libraries, not even their number.

| `Join` | What it may do |
|---|---|
| `Look` | nothing: it only looks |
| `WhenIdle` | select the library if no project is open |
| `CloseProject` | save the open project first. If it cannot be saved, nothing changes. |

| `Joining` | Meaning |
|---|---|
| `Joined` | the library is the current one, read back from Resolve |
| `NotDeclared` | Resolve's list does not have it |
| `Unrecognized` | a PostgreSQL library has its name, but Resolve does not give a usable address: a person has to say |
| `ProjectOpen`, `ProjectNotSaved` | nothing was changed |
| `NotSelected` | declared, but not the current library |

How Resolve writes the address of a PostgreSQL library is not confirmed, hence `Unrecognized`. `select_library` in the self-test tells.

### Opening a project

`open` opens a project of a library, or creates it. It reads the current library back before every change: on another one, it does nothing and answers `OtherLibrary`.

| `Target` | What it does |
|---|---|
| `Known`: identifier and last name | Opens that project, whatever its name is now |
| `New`: provisional name | Creates it under that name. If a project already has it, opens that one: it is what an interrupted creation left |

Resolve opens a project by name only. `open` tries the last name first, then looks through the library: it opens the other projects one after the other and compares the identifier, for 90 seconds at most. If Resolve refuses a project that has the known name, the search stops there with `NotLoaded`: a colleague probably has it open, and may be working in the others too. A project whose name matches but not the identifier is never used.

| `Leave` | What may happen to the project already open |
|---|---|
| `Never` | nothing: the answer is `ProjectOpen` |
| `Only` | it may be left only if it has this identifier |
| `Agreed` | it is saved, then left. If it cannot be saved, nothing changes: `ProjectNotSaved` |

The empty, never saved project that Resolve starts with does not count as open, here and in `join`. A project that was never saved but holds something counts, and Banc does not ask Resolve to save it: that would open a dialog.

`set_up` gives the open project its settings, and renames it. It answers `OtherProject` without touching anything if the open project is not the one named.

- `first` (resolution, frame rate, color) only goes to a project that still has its provisional name and is empty. A project that holds a timeline or a clip is never changed this way.
- `always` (cache, stills and render folders) goes in at each opening.
- Each setting is read back: `Applied`, `Accepted` (Resolve said yes and has no way to read it: the render folder), `Kept` or `Refused`. `Kept` is for the folders in `Setup::keep`: one that belongs to another system, by the way it is written, [stays](projects.md#a-mac-and-a-pc-in-one-project). A setting that already has its value is not written: a new stills path could empty the gallery.
- `Setup::imported` says that the project comes from a version ([reopening an archive](projects.md#reopening)): it is new, and has timelines and settings of its own, that stay.
- The name comes last. A project that still has its provisional name is one whose settings are not finished. If another project has the wanted name, the provisional one stays.

The settings are a closed list (`banc_resolve::settings::Key`). A template of the server never names a Resolve setting.

### Exporting and importing

`export` writes a project of the library to a `.drp`. It opens, closes and switches nothing.

- Resolve exports by name, and only tells the identifier of the open project. The open one is recognized by its identifier. A closed one goes by the name it had when it was last seen open, and that name must be in the library exactly once: otherwise `NotFound`.
- `save` saves the project first if it is the open one. `NotSaved` means that nothing was exported.
- `Exported` means that the file is there and is not empty, whatever Resolve answered.

`import` adds a `.drp` to the library under the first of `names` that no project has, in any folder. It reads the list of projects before and after: `Imported` gives the name that is really there. It never opens the project.

Both look through the folders of the project manager, and leave it on the first one. Both answer `OtherLibrary` when Resolve is not on the library asked for.

### The files of a timeline

`sources` lists the files that the current timeline uses. It only reads: the project, the current timeline and the page shown stay as they are. It answers `OtherLibrary` or `OtherProject`, without reading more, if Resolve is not on the library and the project asked for.

| Field | Content |
|---|---|
| `paths` | each path once, as Resolve gives it: in the form of any system, `name.[0001-0240].dpx` for an image sequence. The sound files synchronized with a clip (`GetAudioMapping`) are there too |
| `generated` | number of items without a clip: titles, generators, adjustment clips. A file that a Fusion composition loads by itself is not seen |
| `unopened` | names of the clips that have no path and that Banc cannot look into |

A timeline nested in another is followed: Resolve links a timeline to its clip of the Media Pool (`GetMediaPoolItem`). It documents nothing to look inside a compound or multicam clip. If it lists one among the timelines, it is followed too. Otherwise it goes in `unopened`, never in silence. `timeline_sources` in the self-test tells.

Video and audio tracks count, disabled ones included. Subtitle tracks have no file. The time limit is three minutes.

### Replacing the file of a clip

`replace` points clips at other files with the same content (`MediaPoolItem.ReplaceClip`). [Consolidation](projects.md#files-imported-from-elsewhere) and [a project begun without Banc](projects.md#a-project-begun-without-banc) are the only callers. It checks the library and the project before and after each clip, since the person may switch meanwhile, and never saves the project.

For each clip it reads every timeline of the project, and keeps the items that use the clip: track, start, end, source range. It also keeps what a person gave to the clip and Resolve can tell: name, color, flags, markers, metadata, in and out points, frame rate, color space, LUT. After the change, all of it must be the same. Otherwise the clip goes back to its first file, the comparison is made again, and the clips after it are not tried.

**Groups.** One comparison of every timeline can cover several clips, as strictly: a group is only accepted if nothing moved in any of its clips and any timeline. Otherwise all of the group goes back, and is compared again. Groups grow (1, 2, 4... 50), so the first clip is always alone, and a Resolve that behaves otherwise is caught on it. On the simulated Resolve, 500 clips take 4.6 s instead of 10.4 s one by one, with about 16 readings of the timelines instead of 500. A real Resolve answers much more slowly, which makes the readings count more.

`Replacement::proxy` names the proxy that the clip has and the one it must have afterwards, or none: `ReplaceClip` may drop it. `Replacement::offline` says that the first file is known to be gone, so the clip could not be put back on a file that plays: a person agreed to its new file. Without it, such a clip is refused (`FileMissing`).

| `Swap` | Meaning |
|---|---|
| `Replaced` | the clip has the new file, and all is as before |
| `Already` | it had it before the call. Nothing was compared |
| `Changed` | the clip is gone, or has another file than the one expected |
| `Attached` | it has a proxy or synchronized sound: not touched |
| `FileMissing` | one of the two files is not here, so there would be no way back: not touched |
| `Refused` | Resolve did not do it |
| `Undone`, `NotUndone` | something moved, and is as before again, or is not |
| `Unchecked` | the project closed before the comparison |

The outcomes can be fewer than the clips: after 60 seconds, or a difference, the others were not tried. `replace_command` in the self-test tells how a real Resolve behaves.

### Originals for clips on their proxies

`link_originals` (`links.py`, `banc_resolve::links`) gives clips made [from the proxies of a camera](ingest.md#clips-on-their-proxies) their originals, with the proxy linked. `replace` assumes the same content and cannot serve: here the size, the format and the colors differ on purpose, and the rest must be proven.

1. Resolve reads both files in a bin of its own (`Banc originals`): same number of frames, frame rate and start timecode, or `Different`.
2. **The shape**: with another ratio, pixel aspect ratio, or other sound tracks, or in a project that does not fit clips to the frame, a clip used in a timeline is a `Doubt`. Nothing is done unless `agreed`.
3. `LinkFullResolutionMedia`, if this Resolve has it (20 and later). If it is missing, or did not leave the clip on its original with its proxy: `ReplaceClip`, then `LinkProxyMedia`.
4. The path and the proxy are read back. Every timeline is compared as in `replace`, with the zoom, position and crop of its items when Resolve gives them, and all that a person gave to the clip. What the file itself says (size, format, codec) may change, and only to the values that Resolve read in step 1.
5. One difference: the clip goes back on its proxy, and is compared again.

Groups grow as in `replace`, up to 10, the first clip alone. `graded` names the clips whose items have a grade. The outcomes are those of `Swap`, with `Linked`, `Different`, `Doubt` and `Unreadable`; `Undone` and `NotUndone` stop the rest. `link_originals` in the self-test tells how a real Resolve behaves.

### What the team says of a clip

`place_notes` (`notes.py`, `banc_resolve::notes`) puts the [good takes and the notes](ingest.md#good-takes-and-notes) on their clips: the flag `Green`, and the field `Comments` of the metadata. Each order says what Banc put there before:

- a flag is added only if there was none, and taken away only if it was Banc's;
- the comments are written only if they are empty and Banc never wrote any, or if they are still the words of Banc;
- both are read again. `Refused` says what is Banc's after all, when this version of Resolve did only a part of it.

The field `Good Take` is left alone: nobody published its form. `clip_notes` in the self-test records it.

### All the media of a project

`media` lists the clips of the whole Media Pool that have a file, used in a timeline or not: identifier, name, path as Resolve gives it, proxy, synchronized sounds. `made` has the names of the clips without a file (compound, multicam, Fusion, generators). It only reads.

`compare` has Resolve say whether a file may be the media of a clip. For each candidate it imports the file in a bin of its own (`Banc comparaison`), reads what Resolve says of it, and deletes it. A clip that a person had imported is never deleted, and a bin left by a cut goes at the next call. After 60 seconds the outcomes can be fewer than the files.

| `Likeness` | Meaning |
|---|---|
| `Same` | same length, frame rate and start timecode, and same size of image with `exact` |
| `Different` | one of them differs |
| `Unknown` | none differs, but Resolve does not give them all, as for a sound or a still. Never to be taken for `Same` |
| `Unreadable` | Resolve does not read the file |
| `Changed`, `Refused` | about the moment, not the file: ask again |

The values of an offline clip are those that Resolve read before its file went away. `existing_media` in the self-test tells whether it keeps them. If it does not, every file found is a doubt, and a person decides.

### Rushes and proxies

Six commands, in `rushes.py` and `banc_resolve::rushes`. [Adding rushes](ingest.md#into-resolve) is the only caller, and says what they are for. All of them check the library and the project, and answer `OtherLibrary` or `OtherProject`. Those that change something check again after each change.

| Command | What it does |
|---|---|
| `import_rushes` | Adds verified entries to the bins of their folders, several folders in a call: a card with its subfolders in one bin, or each folder in its own. Stops after `seconds` and says that there is `more`. Puts the bin and the selected clip of the person back. With `quiet`, answers `Selecting` and does nothing while several clips are selected. Says what became of each file: in the Media Pool, refused, not read, or left `apart` because the rest of its entry was imported before. Fills the empty metadata of the clips it makes with [what the cameras wrote](cameras.md#in-resolve) (`Folder::metadata`), and says nothing of it. `later` names the bins that Resolve does not make or fill |
| `rushes` | Reads the clips of the folder of the rushes, in [any layout](projects.md#the-folders-of-a-project): path, frames, frame rate, size, proxy, LUT |
| `start_proxy` | Makes the temporary bin and timeline, adds the job, puts the settings back, starts the job |
| `follow_proxy` | Percentage and error of one job, by its identifier |
| `sweep_proxy` | Removes what carries a tag: jobs, timeline, bin, preset. Stops a render only with `stop`, and only if no job but ours can be running |
| `attach_proxies` | Compares files with their originals, and links them if asked |

**The tag.** `Banc proxy <id>` names the bin, the timeline and the preset. A job belongs to Banc if its timeline has this name. Nothing else is started, changed or deleted.

**The output folder** of our jobs is `.banc/proxies/<id>/Proxy`. A job that renders into a folder named `Proxy` of the Banc volume belongs to this command. Every other job belongs to a person, and to the tracking of renders (lot 6.1).

**The render settings of the person.** Resolve has no function to read them. `start_proxy` therefore:

1. adds a job with the settings as they are. It is never started, and `GetRenderJobList` tells its target folder;
2. saves the settings as a render preset, which does not hold the target folder;
3. sets those of the proxy and adds the job to render;
4. loads the preset, and sets the target folder again;
5. adds another job, and compares it with the first one. Any difference is `SettingsLost`;
6. deletes these two jobs and the preset, brings back the page, the timeline and the bin, [saves](#starting-a-render), then starts the render.

A person who has no target folder gets `NoTarget` before any setting changes: an empty folder could not be put back.

### Rendering a version

Four commands, in `renders.py` and `banc_resolve::renders`, for [the render queue](render-queue.md#doing-a-job). `export`, `import` and `open` do the rest, and `follow_proxy` follows the job.

| Command | What it does |
|---|---|
| `look_at_renders` | The names of the timelines and of the render presets, and the files of one timeline. If a compound clip cannot be opened, the files of the whole project: more than needed rather than one too few |
| `start_render` | Compares both names again, loads the preset, sets one file, the folder and the name, adds the job and starts it by its identifier |
| `remove_project` | Stops the render of a temporary project, closes it without saving, deletes it, and reads the library again. An open one only with `close`, and only if its identifier is the one expected |
| `quit` | Closes Resolve. Refused while a project is open |

**The tag.** `Banc render ` starts the name of the project. `start_render` and `remove_project` refuse any other. The jobs that the author left in the queue of the version stay there, and are never started. No render setting is put back: the project is deleted.

`render_command` in the self-test tries the preset, the job and the single file, and tells whether this Resolve has `Quit`. Without it, Resolve stays open.

**Drawings of a review** never show: once the timeline is found, `start_render` turns their track off, the nested timelines included. If Resolve does not do it, nothing is rendered.

**The minute of presence.** No call waits for a render, so the background observation goes between two calls. The calls that change something stop by themselves after 60 seconds where they can, and are cut after 3 minutes at most: the time that a presence lasts.

### Comments of a review

Three commands, in `review.py` and `banc_resolve::review`, for [the comments of an export](projects.md#comments-of-an-export-in-the-timeline). They work on the open timeline only.

| Command | What it does |
|---|---|
| `look_at_review` | The start, length, rate and size of the timeline, its markers, and the pictures and tracks of Banc. Changes nothing |
| `add_review` | Pictures first, then markers, 20 and 100 per call at most. Each one is read back. Compares everything else before and after |
| `remove_review` | Takes away the markers, pictures and empty tracks of Banc, then the clips that no timeline uses, and their bin if it is empty |

**What is Banc's.** A marker, by its custom data `banc-review:<comment>:<digest>`. A picture, by the path of its file (`bridge.review_picture`). A track, when it holds such a picture and either has the name `Banc review` or holds nothing else: never by its name alone. Do not recognize them another way.

**The place of a picture is read back.** Neither the frame nor the length that Resolve gives to a still is confirmed. A picture that is not where it was asked is taken away, and the marker carries the address instead. The self-test records the length (`asked`, `got`).

### Errors

| `BridgeError` | Meaning | How it is known |
|---|---|---|
| `ResolveClosed` | Resolve is not running | the list of processes, before the call and after a failure |
| `ScriptingDisabled` | Resolve runs and does not answer | `scriptapp` returns nothing |
| `PythonMissing` | no Python 3 loads Resolve's module | every interpreter found was tried |
| `Rendering` | Resolve renders, and nothing was changed | [see above](#while-resolve-renders) |
| `DialogOpen` | Resolve seems to wait for an answer to a dialog | [see above](#while-a-dialog-waits) |
| `Refused` | Resolve said no, returned nothing, or changed project or database during the call | the return value |
| `TimedOut` | the script was stopped | the time limit, waiting for its turn included: one minute, three for `open`, `export`, `import`, `sources`, `replace`, the commands of a review and those of the rushes, except `follow_proxy` |
| `Failed` | a bug or a damaged installation | anything else |

Resolve gives the same silence when scripting is off, while it starts, while [only its project manager is open](resolve-behavior.md#no-connection-at-all), after the computer slept, and in the free edition. The interface should speak only when `ScriptingDisabled` lasts, and first ask to open a project, then to look at the setting. If Banc still has to turn the setting on, it says that instead (`settings_pending`). Banc turns it on by itself: see [Resolve's preferences](resolve-preferences.md). No error relies on a text that Resolve translates.

### Rules for the callers

- Only from the user session (`banc-session`), never from the service.
- Calls block: use `spawn_blocking` from async code.
- One at a time: `&mut self` in a program, a lock file (`resolve-bridge.lock` in the user's Banc folder) between programs.
- In the background, ask `Pace::due` first: one observation a minute. One `Pace` for the whole session helper. What the user asks for does not wait.

### The background observation

It ignores a temporary project (`Banc render ...`), except to pause the uploads.

`banc_session::presence` holds the only one, and [the versions](projects.md#versions), [consolidation](projects.md#files-imported-from-elsewhere), [the import of the files](ingest.md#the-import) and [the renders](projects.md#renders-made-in-resolve) follow from it. It runs once a minute while Resolve and the tunnel are open, and only if the server knows what to do with it. Lots that need more from Resolve in the background add it to that call.

## One call

1. If Resolve is not running, nothing else starts.
2. At the first call, the bridge looks for a Python. It tries each one by loading Resolve's module, and remembers the first that works. If none works, it tries again after ten minutes, or as soon as another Python is installed.
3. It starts Python isolated from the user's Python settings. The scripts, embedded in the program, then the request go through standard input. No file is written, and the request can be longer than a Windows command line.
4. The script answers with one JSON object, `{"ok": ...}` or `{"error": {"kind", "detail"}}`. What Resolve's library prints goes to standard error.

The search for a running Resolve also starts a short system command (`pgrep`, `tasklist`).

Where Python is looked for:

| System | Places |
|---|---|
| macOS | python.org's versions, newest first, Homebrew, `/usr/local/bin`, Apple's command-line tools, Xcode. Never `/usr/bin/python3`, which offers to install the tools when they are missing. |
| Windows | interpreters registered for the machine, then for the user (PEP 514), newest first, 32-bit ones excluded |
| Linux | `PATH`, `/usr/bin`, `/usr/local/bin` |

When there is none, the admin adds python.org's installer to the manifest, as `pkg`, or as `exe` with the arguments `/quiet InstallAllUsers=1`. The editor has nothing to do. This has not been tried on a real machine.

`RESOLVE_SCRIPT_API` and `RESOLVE_SCRIPT_LIB`, if the user has set them, replace Resolve's default locations.

## Adding a command

1. A function in `resolve-scripts/bridge.py`, or in `rushes.py` for the rushes, and its name in `handle` or `COMMANDS`.
2. A method of `Bridge`, implemented by `ScriptBridge` and `FakeBridge`. If it changes something in Resolve, `TimedOut` does not say whether the change was made: read it back.
3. The function in `resolve-scripts/simulated/Modules/DaVinciResolveScript.py`, if it is a new one of Resolve's API.
4. A contract in `crates/banc-resolve/tests/contract.rs`, which runs on both bridges.
5. A check in `resolve-scripts/bridge_check.py` for each behavior that nobody has confirmed.

A test of another crate uses `FakeBridge` and arranges `FakeBridge::world`.

## The self-test

`banc-session bridge-check` tries on a real Resolve what section 12 of the plan assumes, and prints a JSON report. It saves the open project, creates a temporary one, works in it, deletes it and opens the first one again. It stops before doing anything if the open project cannot be saved, or if Resolve renders.

After each check it waits for the real end of its renders, even if the check failed, and until Resolve says again which library is open. It gives Resolve 20 seconds for that. Otherwise the next checks are `not_tried`. It cleans up in the same order, and tries for a few seconds: the render ends, the temporary project closes, the first one opens again, the temporary one is deleted. If someone opened another project meanwhile, that one stays open.

The project without a name that Resolve starts with is not saved, which would open a dialog, and not opened again.

`library_lost` lists each time Resolve hid its library without a render: the check, the last 12 calls that changed something, with how long each took and how long before, and how long the library stayed hidden. Names of functions only. `during_render` comes late, so that it cannot be the cause of what another check finds.

1. Open Resolve on a saved project, on a local library. Nobody else should be working in the project. Run it once more with the shared library open: only that shows how Resolve writes its address.
2. Run the command, and do not touch Resolve until it ends (eight minutes at most):

   ```sh
   banc bridge-check --json > bridge-check.json
   ```

   It asks before it starts. Without `--json`, it prints one line per check. `banc report` also takes the last one made. In a terminal of the machine itself: over SSH, Resolve is not reached.

3. Check that Resolve is back on the first project, and that no `Banc bridge-check ...` project is left. `cleanup` says so in the report. If the command was interrupted, delete that project by hand. If `dialog_waits` is true, nothing was put back: answer the message in Resolve, open your project, delete the temporary one, then run the command again.
4. Add the result to [`resolve-behavior.md`](resolve-behavior.md).

The report contains no path, no project name and no database name. Only the message of a `python_missing` error names paths, those of the interpreters tried. Each check has a status: `works`, `differs` (Resolve does something else, see `facts`), `failed` (an error) or `not_tried` (with the reason). Exit code 1 means there is no report, and `error` says why.

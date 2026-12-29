"""Brings the rushes and the assets of a project into Resolve, and makes proxies.

The part of the bridge that touches a person's Media Pool and render queue
(docs/resolve-bridge.md). What Banc makes there for itself, a bin, a timeline,
a render preset and jobs, has one name that nobody else uses, the `tag` of the
request. Only that is ever started, changed or deleted.
"""

import re
import time

import bridge

COMPLETE = 100
# Entries given to Resolve at once: what a cut call may leave half done.
BATCH = 20
NAMES_KEPT = 20
# Longest time to write what the cameras wrote, after the files of a call.
SECONDS_OF_FACTS = 3
# After a change of the settings, Resolve gives no job for a moment: up to
# 1 second on a PC and 2.5 on a Mac, the slowest that were measured.
JOB_SECONDS = 10
JOB_PAUSE = 0.25
# Before a render, for Resolve to end by itself the save of what was just made.
SETTLE_SECONDS = 2
UNMANAGED = "davinciYRGB"
# Left by cameras beside the clips, and made by programs: not rushes.
SKIPPED_FOLDERS = ("proxy", "sub", "thmbnl")
# A folder of rushes in a plain path, in any layout of a project.
# `banc_proto::folders::may_hold_rushes` says the same.
RUSHES = re.compile(r"(?:^|/)[0-9]*[ _-]*rush(?:e?s)?/")
SEQUENCE = re.compile(r"^(.*)\[(\d+)-(\d+)\]([^/]*)$")
NUMBERED = re.compile(r"^(.*?)(\d+)([^\d/]*)$")
# Numbered images that Banc gives to Resolve as one clip (`runs_of_images`).
# Programs write these formats. Not JPEG nor raw formats: those are photos.
SEQUENCE_FORMATS = (".cin", ".dpx", ".exr", ".png", ".tga", ".tif", ".tiff")
# What a camera writes as one moving picture: `banc_proto::proxies::MOVIES`.
MOVIES = (
    *(".avi", ".braw", ".cine", ".crm", ".m2ts", ".m4v", ".mkv", ".mov", ".mp4", ".mpg"),
    *(".mts", ".mxf", ".r3d", ".webm"),
)
IMAGE = re.compile(r"^(.*?)(\d{4,7})(\.[A-Za-z]+)$")
SHORTEST_SEQUENCE = 5
# How cameras, phones and scanners start the names of their pictures.
PHOTOS = re.compile(r"^(_?MG|IMG|DSC[A-Z]?|DJI|GOPR|G|GP|MVI|P|PXL|SCAN)[ ._-]?$", re.IGNORECASE)
# In the description of a render job, what is new for each one.
OWN_OF_A_JOB = ("JobId", "RenderJobName")


class Session:
    """The one project that may be touched, looked at again before each change."""

    def __init__(self, resolve, request):
        self.resolve = resolve
        self.manager = bridge.need(resolve, "GetProjectManager")
        self.library = bridge.Library(self.manager, request["library"])
        self.wanted = request["project"]
        self.project = None
        self.pool = None

    def elsewhere(self):
        """What else is open, None if it is the right project."""
        if not self.library.is_open():
            return "other_library"
        return None if self.library.open_id() == self.wanted else "other_project"

    def is_hidden(self):
        """True while a render hides which library is open."""
        return bridge.library_now(self.manager) is None

    def enter(self, during_render=False):
        """What else is open, None once the right project is at hand.

        `during_render` is for what follows or stops a render of Banc's: the
        identifier of the project, which the caller got from the team's
        library, then stands for the library.
        """
        if during_render and self.is_hidden():
            found = None if self.library.open_id() == self.wanted else "other_project"
        else:
            found = self.elsewhere()
        if found is None:
            self.project = bridge.need(self.manager, "GetCurrentProject")
            self.pool = bridge.need(self.project, "GetMediaPool")
        return found

    def change(self, target, name, *args):
        if self.elsewhere() is not None:
            raise bridge.BridgeError(bridge.REFUSED, "another project was opened during the call")
        return self.library.unless_hidden(bridge.call(target, name, *args))

    def stop(self):
        """Stops the render, the one change made without a library to check.

        For a render that is proven to be Banc's, and no other. True once it
        is really over: the library can be checked again.
        """
        if self.library.open_id() != self.wanted:
            raise bridge.BridgeError(bridge.REFUSED, "another project was opened during the call")
        return bridge.stop_rendering(self.project)


def attempt(function, *args):
    """For what puts things back: one failure does not prevent the rest."""
    try:
        return function(*args)
    except Exception:
        return None


def is_same_thing(first, second):
    """False in doubt: a bin has no identifier in every version of Resolve."""
    if first is None or not bridge.has(first, "GetUniqueId"):
        return False
    identifier = attempt(bridge.call, first, "GetUniqueId")
    return bool(identifier) and identifier == attempt(bridge.call, second, "GetUniqueId")


class Place:
    """Where the person is in Resolve: page, timeline and bin."""

    def __init__(self, session):
        self.session = session
        self.page = self.read(session.resolve, "GetCurrentPage")
        self.timeline = self.read(session.project, "GetCurrentTimeline")
        self.bin = self.read(session.pool, "GetCurrentFolder")

    @staticmethod
    def read(target, name):
        return bridge.call(target, name) if bridge.has(target, name) else None

    def restore(self, without=None):
        """`without` is the tag of what was deleted meanwhile."""
        session = self.session
        for target, name, value in (
            (session.project, "SetCurrentTimeline", self.timeline),
            (session.pool, "SetCurrentFolder", self.bin),
        ):
            if value is None or attempt(bridge.call, value, "GetName") in (None, without):
                continue
            # Nothing is changed around a render that does not have to be.
            now = attempt(self.read, target, name.replace("Set", "Get", 1))
            if not is_same_thing(now, value):
                attempt(session.change, target, name, value)
        if self.page and self.read(session.resolve, "GetCurrentPage") != self.page:
            attempt(session.change, session.resolve, "OpenPage", self.page)


# ---------------------------------------------------------------- the import


def plain(path):
    return path.replace("\\", "/").lower()


def inside(path, roots):
    """The path in the project's folder, in lower case, whatever system wrote it."""
    path = plain(path)
    for folder in roots:
        root = plain(folder).rstrip("/") + "/"
        if path.startswith(root):
            return path[len(root) :]
    return None


def files_of(entry):
    """The files of an entry of the Media Storage: several for an image sequence."""
    found = SEQUENCE.match(entry)
    if found is None:
        return [entry]
    before, first, last, after = found.groups()
    numbers = range(int(first), int(last) + 1)
    return [f"{before}{number:0{len(first)}d}{after}" for number in numbers]


class Known:
    """What the Media Pool holds, wherever a person put it since."""

    def __init__(self, project, roots):
        self.roots = roots
        self.files = set()
        self.sequences = {}
        self.clips = {}
        self.read(bridge.pool_clips(project))

    def read(self, clips):
        for clip in clips:
            path = inside(bridge.clip_path(clip) or "", self.roots)
            found = None if path is None else SEQUENCE.match(path)
            if found is not None:
                before, first, last, after = found.groups()
                span = (int(first), int(last))
                self.sequences.setdefault((before, after), []).append(span)
            elif path is not None:
                self.files.add(path)
                self.clips[path] = clip

    def has(self, entry):
        """A sequence that grew since is the same one."""
        found = SEQUENCE.match(entry)
        if found is not None:
            before, first, last, after = found.groups()
        elif entry in self.files:
            return True
        else:
            found = NUMBERED.match(entry)
            if found is None:
                return False
            before, first, after = found.groups()
            last = first
        spans = self.sequences.get((before, after), [])
        return any(start <= int(last) and int(first) <= end for start, end in spans)


def media_entries(storage, folder, deep=True):
    """What Resolve reads in a folder, and below if `deep`, as it groups it."""
    folders = [folder]
    while folders:
        folder = folders.pop()
        yield from sorted(bridge.call(storage, "GetFileList", folder) or [])
        for child in (bridge.call(storage, "GetSubFolderList", folder) or []) if deep else []:
            if plain(child).rstrip("/").rsplit("/", 1)[-1] not in SKIPPED_FOLDERS:
                folders.append(child)


def image_of(path):
    """Prefix, digits and extension of an image that may be one of a sequence."""
    found = IMAGE.match(path)
    if found is None or "%" in path:
        # Resolve is given a pattern: another `%` would be read as a part of it.
        return None
    before, _, after = found.groups()
    name = before.replace("\\", "/").rsplit("/", 1)[-1]
    # A digit before: a longer number, as a date.
    if after.lower() not in SEQUENCE_FORMATS or PHOTOS.match(name) or name[-1:].isdigit():
        return None
    return found.groups()


def runs_of_images(paths):
    """The image sequences among the entries of a folder, as lists of paths.

    Resolve lists the images one by one (docs/resolve-behavior.md). A sequence
    has one prefix, one number of digits, one extension, and no hole: with one,
    each side is a sequence. In doubt, the images stay apart.
    """
    groups = {}
    for path in paths:
        found = image_of(path)
        if found is not None:
            before, digits, after = found
            groups.setdefault((before, len(digits), after), {})[int(digits)] = path
    runs = []
    for images in groups.values():
        run = []
        for value in sorted(images):
            if value - 1 not in images:
                run = []
                runs.append(run)
            run.append(images[value])
    return [run for run in runs if len(run) >= SHORTEST_SEQUENCE]


def sequence_of(run):
    """The entry that names all these images, and what `ImportMedia` takes."""
    before, first, after = IMAGE.match(run[0]).groups()
    last = IMAGE.match(run[-1]).group(2)
    pattern = {
        "FilePath": f"{before}%0{len(first)}d{after}",
        "StartIndex": int(first),
        "EndIndex": int(last),
    }
    return f"{before}[{first}-{last}]{after}", pattern


def grouped(listed, is_alone):
    """Entries with what to give to Resolve for them: a path, or a pattern.

    `is_alone` tells an image that must not become a part of a sequence.
    """
    listed = list(listed)
    instead = {}
    for run in runs_of_images(listed):
        if not any(is_alone(path) for path in run):
            instead.update(dict.fromkeys(run))
            instead[run[0]] = sequence_of(run)
    entries = (instead.get(path, (path, path)) for path in listed)
    return [entry for entry in entries if entry is not None]


def bin_of(session, names):
    """The bin with this path, made if it is not there. None if Resolve refuses."""
    folder = bridge.need(session.pool, "GetRootFolder")
    for name in names:
        children = bridge.call(folder, "GetSubFolderList") or []
        child = next((one for one in children if bridge.need(one, "GetName") == name), None)
        folder = child or session.change(session.pool, "AddSubFolder", folder, name)
        if folder is None:
            return None
    return folder


class Sorted:
    """What becomes of the fresh files of a folder, those that no clip ever had."""

    def __init__(self):
        # Entries to give to Resolve, with what it takes for them.
        self.wanted = []
        # How many entries are there already, and their files.
        self.already = 0
        self.there = []
        # In a sequence with images that had a clip once: a person deleted it.
        self.apart = []
        # Not listed by Resolve as media.
        self.unread = []
        # Originals whose clip is on its proxy: they go into that clip.
        self.proxied = []


def beside(known, entry, folder):
    """The file of a clip that is this one in its other size, None without one.

    `folder` is that of the other size, seen from the folder of the entry.
    """
    if SEQUENCE.match(entry):
        return None
    at, _, name = entry.rpartition("/")
    if folder == "..":
        at = at.rpartition("/")[0]
    else:
        at = f"{at}/{folder}"
    start = f"{at}/{name.rpartition('.')[0]}."
    found = (one for one in known.files if one.startswith(start) and one.endswith(MOVIES))
    return next((one for one in found if "." not in one[len(start) :]), None)


def sort_entries(session, part, known):
    roots = known.roots
    verified = {plain(path): path for path in part["files"]}
    fresh = {plain(path): path for path in part["fresh"]}
    storage = bridge.need(session.resolve, "GetMediaStorage")
    found, read = Sorted(), set()

    def is_verified(path):
        """False for what someone added beside the others. Before the grouping:
        such an image is a hole, and no sequence goes over it."""
        return all(name in verified for name in files_of(inside(path, roots) or path))

    def is_alone(path):
        """In the Media Pool as a still, as an older version of Banc did."""
        return inside(path, roots) in known.files

    listed = media_entries(storage, part["folder"], part["deep"])
    for name, source in grouped(filter(is_verified, listed), is_alone):
        entry = inside(name, roots)
        files = files_of(entry)
        read.update(files)
        new = [fresh[file] for file in files if file in fresh]
        if not new:
            continue
        is_proxy = bridge.is_on_proxy(entry)
        if known.has(entry):
            found.already += 1
            found.there += new
        elif is_proxy and beside(known, entry, ".."):
            # The clip has its original, which the team was not told.
            found.apart += new
        elif not is_proxy and entry.endswith(MOVIES) and beside(known, entry, "proxy"):
            # The same for a clip on its proxy: its mark was not written.
            found.proxied += new
            found.there.append(beside(known, entry, "proxy"))
        elif len(new) == len(files):
            found.wanted.append((entry, source))
        else:
            found.apart += new
    found.unread = [path for name, path in fresh.items() if name not in read]
    return found


def images_of(pattern):
    numbers = range(pattern["StartIndex"], pattern["EndIndex"] + 1)
    return [pattern["FilePath"] % number for number in numbers]


def has_moved(session, folder):
    """Whether the person opened another bin. No in doubt."""
    now = attempt(bridge.call, session.pool, "GetCurrentFolder")
    known = [one for one in (now, folder) if one is not None and bridge.has(one, "GetUniqueId")]
    return len(known) == len((now, folder)) and not is_same_thing(now, folder)


def import_folder(session, part, wanted, deadline):
    """Gives entries to Resolve in the bin of their folder, for as long as there is time.

    Returns the bin and those it was given. No bin if Resolve does not make or
    open it. A sequence that Resolve refuses becomes its images, in `wanted`
    too. The clips go into the bin that is shown: Banc stops if the person
    opens another one.
    """
    folder = bin_of(session, part["bins"])
    if folder is None or not session.change(session.pool, "SetCurrentFolder", folder):
        return None, []
    storage = bridge.need(session.resolve, "GetMediaStorage")
    tried = []
    while len(tried) < len(wanted) and not (tried and time.monotonic() >= deadline):
        if has_moved(session, folder):
            break
        entry, source = wanted[len(tried)]
        if isinstance(source, dict):
            if session.change(session.pool, "ImportMedia", [source]):
                tried.append((entry, source))
            else:
                images = zip(files_of(entry), images_of(source))
                wanted[len(tried) : len(tried) + 1] = images
            continue
        batch = []
        for entry, source in wanted[len(tried) : len(tried) + BATCH]:
            if isinstance(source, dict):
                break
            batch.append((entry, source))
        session.change(storage, "AddItemListToMediaPool", [path for _, path in batch])
        tried += batch
    return folder, tried


def fill_metadata(session, clip, facts, refused):
    """Gives a clip what the camera wrote, where the clip has nothing.

    What Resolve read by itself, or a person typed, stays. `refused` gets the
    names that this version of Resolve does not know.
    """
    if not (bridge.has(clip, "GetMetadata") and bridge.has(clip, "SetMetadata")):
        return
    there = bridge.call(clip, "GetMetadata") or {}
    known = {name: value for name, value in facts.items() if name not in refused}
    missing = {name: value for name, value in known.items() if not there.get(name)}
    if not missing or session.change(clip, "SetMetadata", missing):
        return
    # One name that it does not know may have stopped them all.
    for name, value in missing.items():
        if not session.change(clip, "SetMetadata", name, value):
            refused.add(name)


def describe_new(session, part, clips, refused, deadline):
    """The metadata of the clips that were just made: nobody waits for it."""
    for path, facts in part.get("metadata", {}).items():
        if time.monotonic() >= deadline:
            return
        if plain(path) in clips:
            fill_metadata(session, clips[plain(path)], facts, refused)


class Glance:
    """The bin and the clip that the person looks at, for an import beside them."""

    def __init__(self, session):
        self.session = session
        self.bin = Place.read(session.pool, "GetCurrentFolder")
        self.selected = selected_clips(session)

    def restore(self, ours):
        """`ours` is the bin that the import opened last."""
        session = self.session
        if self.bin is None or has_moved(session, ours):
            return
        if not is_same_thing(ours, self.bin):
            attempt(session.change, session.pool, "SetCurrentFolder", self.bin)
        # Resolve takes one clip only.
        if len(self.selected) != 1 or not bridge.has(session.pool, "SetSelectedClip"):
            return
        identifiers = [
            [attempt(bridge.call, clip, "GetMediaId") for clip in clips]
            for clips in (selected_clips(session), self.selected)
        ]
        if identifiers[0] != identifiers[1]:
            attempt(session.change, session.pool, "SetSelectedClip", self.selected[0])


def selected_clips(session):
    """Empty for a version of Resolve that does not tell."""
    if not bridge.has(session.pool, "GetSelectedClips"):
        return []
    return attempt(bridge.call, session.pool, "GetSelectedClips") or []


def import_rushes(resolve, request):
    """Adds verified files to their bins. Moves and deletes nothing.

    Folder after folder, until the time is over: Resolve answers nobody while
    it reads files, so each call is short, and the caller waits between two.
    """
    session = Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    if request["quiet"] and len(selected_clips(session)) > 1:
        # It could not be put back: the person may be about to use them.
        return {"state": "selecting"}
    deadline = time.monotonic() + request["seconds"]
    if bridge.has(session.pool, "RefreshFolders"):
        # The bins that colleagues made.
        session.change(session.pool, "RefreshFolders")
    known = Known(session.project, request["roots"])
    done = {name: [] for name in ("there", "refused", "apart", "unread", "later", "proxied")}
    imported, already, more = 0, 0, False
    glance, ours, unnamed = None, None, set()
    try:
        for number, part in enumerate(request["folders"]):
            if number and (time.monotonic() >= deadline or (ours and has_moved(session, ours))):
                more = True
                break
            found = sort_entries(session, part, known)
            already += found.already
            done["there"] += found.there
            done["apart"] += found.apart
            done["unread"] += found.unread
            done["proxied"] += found.proxied
            if not found.wanted:
                continue
            glance = glance or Glance(session)
            folder, tried = import_folder(session, part, found.wanted, deadline)
            if folder is None:
                done["later"].append(part["bins"])
                continue
            ours = folder
            more = more or len(tried) < len(found.wanted)
            # What Resolve answers is not enough: the bin is read again, and
            # all of them before saying that a file was refused.
            known.read(bridge.call(folder, "GetClipList") or [])
            if not all(known.has(entry) for entry, _ in tried):
                known = Known(session.project, request["roots"])
            paths = {plain(path): path for path in part["fresh"]}
            for entry, _ in tried:
                is_there = known.has(entry)
                imported += is_there
                done["there" if is_there else "refused"] += [paths[one] for one in files_of(entry)]
            until = max(deadline, time.monotonic()) + SECONDS_OF_FACTS
            made = {entry: known.clips[entry] for entry, _ in tried if entry in known.clips}
            attempt(describe_new, session, part, made, unnamed, until)
    finally:
        if ours is not None:
            glance.restore(ours)
    elsewhere = session.elsewhere()
    if elsewhere is not None:
        return {"state": elsewhere}
    return {"state": "done", "imported": imported, "already": already, "more": more, **done}


# ------------------------------------------------------------- looking at them


def number(value):
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def describe_clip(clip):
    read = {
        name: bridge.call(clip, "GetClipProperty", name)
        for name in ("Frames", "FPS", "Resolution", "Input LUT", "Proxy Media Path")
    }
    sides = [int(side) for side in re.findall(r"\d+", str(read["Resolution"] or ""))]
    has_size = len(sides) == 2  # noqa: PLR2004
    frames = number(read["Frames"])
    return {
        "id": bridge.need(clip, "GetMediaId"),
        "name": bridge.need(clip, "GetName"),
        "path": bridge.clip_path(clip),
        "proxy": bool(read["Proxy Media Path"]),
        "frames": None if frames is None else int(frames),
        "fps": number(read["FPS"]),
        "size": sides if has_size else None,
        "lut": bool(read["Input LUT"]),
    }


def list_rushes(resolve, request):
    """The clips whose file is in a folder of rushes. Changes nothing."""
    session = Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    clips = [
        describe_clip(clip)
        for clip in bridge.pool_clips(session.project)
        if RUSHES.search(plain(bridge.clip_path(clip) or ""))
    ]
    elsewhere = session.elsewhere()
    return {"state": elsewhere} if elsewhere else {"state": "clips", "clips": clips}


# -------------------------------------------------------------- one proxy


def jobs_of(project, tag):
    jobs = bridge.call(project, "GetRenderJobList") or []
    return [job for job in jobs if job.get("TimelineName") == tag]


def add_job(session, tag):
    """Adds a job with the current settings. Gives its description if it is plainly ours."""
    return add_job_counted(session, tag)[0]


def add_job_counted(session, tag):
    """The same, and how many times Resolve was asked.

    The list of the jobs is compared before each new try, after the pause, so
    as never to add two.
    """
    project = session.project
    before = bridge.render_jobs(project)
    known = [job["JobId"] for job in before or []]
    deadline = time.monotonic() + JOB_SECONDS
    tries = 0
    while True:
        is_last = time.monotonic() > deadline
        tries += 1
        identifier = session.change(project, "AddRenderJob")
        if identifier:
            found = next((job for job in jobs_of(project, tag) if job["JobId"] == identifier), None)
            if found is None:
                # Nothing would tell it from a person's job later.
                session.change(project, "DeleteRenderJob", identifier)
            return found, tries
        time.sleep(JOB_PAUSE)
        now = bridge.render_jobs(project)
        if before is None or now is None:
            return None, tries
        new = [job for job in now if job["JobId"] not in known]
        if new:
            # Added after all, or by the person: only the tag tells.
            is_ours = len(new) == 1 and new[0].get("TimelineName") == tag
            return new[0] if is_ours else None, tries
        if is_last:
            return None, tries


def comparable(job):
    return {name: value for name, value in job.items() if name not in OWN_OF_A_JOB}


def put_settings_back(session, tag, output, mode=None, current=None):
    """Gives the person's render settings back, from the preset and the first job.

    Resolve has no function to read its settings: a job made before the change
    tells them, the target folder included. It stays in the queue, never
    started, until a job made after is the same: a call that is cut can be
    finished by the next one. False if a setting is not as before.
    """
    project = session.project
    kept = [job for job in jobs_of(project, tag) if not is_target(job, output)]
    if not kept:
        return True
    session.change(project, "LoadRenderPreset", tag)
    session.change(project, "SetRenderSettings", {"TargetDir": kept[0]["TargetDir"]})
    if current:
        name, codec = current.get("format"), current.get("codec")
        session.change(project, "SetCurrentRenderFormatAndCodec", name, codec)
    if mode is not None:
        session.change(project, "SetCurrentRenderMode", mode)
    now = add_job(session, tag)
    same = now is not None and comparable(now) == comparable(kept[0])
    if now is not None:
        session.change(project, "DeleteRenderJob", now["JobId"])
    session.change(project, "DeleteRenderPreset", tag)
    for job in reversed(kept):
        session.change(project, "DeleteRenderJob", job["JobId"])
    return same


def is_target(job, output):
    return bridge.same_path(job.get("TargetDir"), output)


def find_codec(project, wanted):
    """The name of a codec, by its profile: `DNXHRLB`, `PRORES422LT`, `H264`.

    Only this one: `ProRes 422` is also how the names of its variants start.
    What Resolve adds after a DNxHR profile, as in `DNxHR HQX 10-bit`, is not
    another profile.
    """
    depth = r"(\d+BIT)?" if wanted.startswith("DNXHR") else ""
    for description, name in (bridge.call(project, "GetRenderCodecs", "mov") or {}).items():
        for text in (description, name):
            plain = re.sub(r"[^A-Z0-9]", "", text.upper())
            if re.fullmatch("(APPLE)?" + wanted + depth, plain):
                return name
    return None


def add_proxy_job(session, request, codec, rate):
    """The job of a proxy. The render settings are as before when this returns."""
    project, tag, output = session.project, request["tag"], request["output"]
    before = add_job(session, tag)
    if before is None or not before.get("TargetDir"):
        return "no_target"
    mode = bridge.call(project, "GetCurrentRenderMode")
    current = bridge.call(project, "GetCurrentRenderFormatAndCodec")
    if not session.change(project, "SaveAsNewRenderPreset", tag):
        return "refused"
    settings = {
        "SelectAllFrames": True,
        "TargetDir": output,
        "ExportVideo": True,
        "ExportAudio": True,
        "FormatWidth": request["width"],
        "FormatHeight": request["height"],
    }
    # One by one: some codecs refuse some of them, and the proxy is compared
    # with its original anyway.
    others = {
        "FrameRate": rate,
        "AddFrameHandles": 0,
        "UseFullExtents": False,
        "DataBurnIn": "None",
        "ReplaceExistingFilesInPlace": False,
    }
    job = None
    try:
        if (
            session.change(project, "SetCurrentRenderFormatAndCodec", "mov", codec)
            and session.change(project, "SetCurrentRenderMode", 0)
            and session.change(project, "SetRenderSettings", settings)
        ):
            for name, value in others.items():
                session.change(project, "SetRenderSettings", {name: value})
            job = add_job(session, tag)
    finally:
        same = put_settings_back(session, tag, output, mode, current)
    if not same:
        return "settings_lost"
    return job if job is not None and is_target(job, output) else "refused"


def make_timeline(session, request, clip, rate):
    """A timeline that holds the clip alone. Gives why not, or None."""
    project, pool, tag = session.project, session.pool, request["tag"]
    if not bridge.timeline_name_is_free(project, tag):
        return "refused"
    folder = bin_of(session, [tag])
    if folder is None or not session.change(pool, "SetCurrentFolder", folder):
        return "held"
    timeline = session.change(pool, "CreateEmptyTimeline", tag)
    if timeline is None:
        return "held"
    # Before the clip: a timeline keeps the frame rate it has then.
    session.change(timeline, "SetSetting", "useCustomSettings", "1")
    for name, value, why in (
        ("timelineFrameRate", f"{rate:g}", "refused"),
        ("timelineResolutionWidth", str(request["width"]), "refused"),
        ("timelineResolutionHeight", str(request["height"]), "refused"),
        # A managed project would write its output colors into the proxy.
        ("colorScienceMode", UNMANAGED, "color"),
    ):
        if not bridge.same_setting(bridge.call(timeline, "GetSetting", name), value):
            session.change(timeline, "SetSetting", name, value)
        if not bridge.same_setting(bridge.call(timeline, "GetSetting", name), value):
            return why
    session.change(project, "SetCurrentTimeline", timeline)
    start = bridge.call(clip, "GetClipProperty", "Start TC")
    if start and bridge.has(timeline, "SetStartTimecode"):
        session.change(timeline, "SetStartTimecode", start)
    return None if session.change(pool, "AppendToTimeline", [clip]) else "refused"


def find_clip(project, identifier):
    clips = bridge.pool_clips(project)
    return next((one for one in clips if bridge.need(one, "GetMediaId") == identifier), None)


def prepare(session, request):
    """The description of the job to start, or why there is none."""
    clip = find_clip(session.project, request["clip"])
    if clip is None or not bridge.same_path(bridge.clip_path(clip), request["path"]):
        return "changed"
    rate = number(bridge.call(clip, "GetClipProperty", "FPS"))
    if bridge.call(clip, "GetClipProperty", "Proxy Media Path") or not rate:
        return "changed"
    codec = find_codec(session.project, request["codec"])
    if codec is None:
        return "no_codec"
    return make_timeline(session, request, clip, rate) or add_proxy_job(
        session, request, codec, rate
    )


def settle(session):
    """Leaves nothing for Resolve to save when a render starts. False if it did not save.

    On a Mac far from its library, Resolve twice failed to save a timeline
    made 4 seconds before, as its render started, and then waited in a dialog
    (docs/resolve-behavior.md). That two saves met is a guess: this keeps them
    apart, and is not proven to be enough.
    """
    time.sleep(SETTLE_SECONDS)
    return bool(session.change(session.manager, "SaveProject"))


def start_proxy(resolve, request):
    """Starts the render of one clip, and only it. Does not wait for its end."""
    session = Session(resolve, request)
    if session.is_hidden():
        return {"state": "not_started", "reason": "rendering"}
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    if bridge.is_rendering(session.project):
        return {"state": "not_started", "reason": "rendering"}
    place = Place(session)
    try:
        found = prepare(session, request)
    finally:
        # Before the render: Resolve must not change timeline during one.
        place.restore()
    if isinstance(found, dict):
        ready = settle(session)
        if ready and session.change(session.project, "StartRendering", [found["JobId"]]):
            return {"state": "started", "job": found["JobId"], "page": place.page}
        found = "refused"
    if clean(session, request["tag"], request["output"]) == "settings_lost":
        found = "settings_lost"
    return {"state": "not_started", "reason": found}


def follow_proxy(resolve, request):
    """Where a job stands. Its text is translated: never read."""
    session = Session(resolve, request)
    elsewhere = session.enter(during_render=True)
    if elsewhere is not None:
        return {"state": elsewhere}
    jobs = bridge.call(session.project, "GetRenderJobList") or []
    if not any(job.get("JobId") == request["job"] for job in jobs):
        return {"state": "gone"}
    # In this order: a render that ends in between is seen as running.
    running = bridge.is_rendering(session.project)
    status = bridge.call(session.project, "GetRenderJobStatus", request["job"]) or {}
    return {
        "state": "job",
        "running": running,
        "percent": int(number(status.get("CompletionPercentage")) or 0),
        "failed": bool(status.get("Error")),
    }


# --------------------------------------------------------------- the end of it


def clean_pool(session, tag, output):
    """Deletes the timeline and the bin of this tag. False if a person put something there."""
    project, pool = session.project, session.pool
    count = int(bridge.need(project, "GetTimelineCount"))
    timelines = [bridge.need(project, "GetTimelineByIndex", n) for n in range(1, count + 1)]
    ours = [one for one in timelines if bridge.need(one, "GetName") == tag]
    if ours:
        session.change(pool, "DeleteTimelines", ours)
    root = bridge.need(pool, "GetRootFolder")

    def bins():
        children = bridge.call(root, "GetSubFolderList") or []
        return [one for one in children if bridge.need(one, "GetName") == tag]

    for folder in bins():
        clips = bridge.call(folder, "GetClipList") or []
        checked = [one for one in clips if is_checked(one, output)]
        if checked:
            session.change(pool, "DeleteClips", checked)
        if not (bridge.call(folder, "GetClipList") or bridge.call(folder, "GetSubFolderList")):
            shown = Place.read(pool, "GetCurrentFolder")
            if shown is None or bridge.call(shown, "GetName") in (None, tag):
                session.change(pool, "SetCurrentFolder", root)
            session.change(pool, "DeleteFolders", [folder])
    return not bins()


def is_checked(clip, output):
    """A proxy that was only imported to be compared: ours, or one beside its original."""
    path = plain(bridge.clip_path(clip) or "")
    folder = path.rsplit("/", 1)[0]
    return folder == plain(output).rstrip("/") or folder.rsplit("/", 1)[-1] == "proxy"


def clean(session, tag, output):
    """Deletes everything that has this tag, and nothing else."""
    project = session.project
    place = Place(session)
    count = int(bridge.need(project, "GetTimelineCount"))
    timelines = [bridge.need(project, "GetTimelineByIndex", n) for n in range(1, count + 1)]
    ours = next((one for one in timelines if bridge.need(one, "GetName") == tag), None)
    state = "clean"
    if ours is not None and jobs_of(project, tag) and has_preset(project, tag):
        # The two jobs that are compared must come from the same timeline.
        session.change(project, "SetCurrentTimeline", ours)
        if not put_settings_back(session, tag, output):
            state = "settings_lost"
    if has_preset(project, tag):
        session.change(project, "DeleteRenderPreset", tag)
    for job in jobs_of(project, tag):
        session.change(project, "DeleteRenderJob", job["JobId"])
    if not clean_pool(session, tag, output) and state == "clean":
        state = "left"
    place.restore(without=tag)
    return state


def has_preset(project, tag):
    presets = bridge.call(project, "GetRenderPresetList") or []
    return any(
        tag in (preset.values() if isinstance(preset, dict) else [preset]) for preset in presets
    )


def is_ours_running(project, tag, output):
    """True if the render in progress can only be ours."""

    def percent(job):
        status = bridge.call(project, "GetRenderJobStatus", job["JobId"]) or {}
        return int(number(status.get("CompletionPercentage")) or 0)

    jobs = bridge.call(project, "GetRenderJobList") or []
    ours = [job for job in jobs if job.get("TimelineName") == tag and is_target(job, output)]
    others = [job for job in jobs if job.get("TimelineName") != tag]
    return any(percent(job) < COMPLETE for job in ours) and not any(
        0 < percent(job) < COMPLETE for job in others
    )


def sweep_proxy(resolve, request):
    """Removes what the proxy of this tag left in Resolve. Can be asked again.

    Its render is stopped first if it still runs. The rest waits until that is
    really over, and until Resolve says again which library is open.
    """
    session = Session(resolve, request)
    elsewhere = session.enter(during_render=True)
    if elsewhere is not None:
        return {"state": elsewhere}
    project, tag, output = session.project, request["tag"], request["output"]
    if bridge.is_rendering(project):
        if not (request["stop"] and is_ours_running(project, tag, output)):
            return {"state": "rendering"}
        if not session.stop():
            return {"state": "rendering"}
        elsewhere = session.elsewhere()
        if elsewhere is not None:
            return {"state": elsewhere}
    state = clean(session, tag, output)
    page = request["page"]
    # Resolve goes there to render.
    if page and page != "deliver" and Place.read(resolve, "GetCurrentPage") == "deliver":
        attempt(session.change, resolve, "OpenPage", page)
    return {"state": state}


# ------------------------------------------------------------------ the link


def is_same_media(original, proxy):
    """Same length, frame rate and start. A drop frame is written `;` or `:`."""

    def read(clip):
        frames, rate = (number(bridge.call(clip, "GetClipProperty", n)) for n in ("Frames", "FPS"))
        start = str(bridge.call(clip, "GetClipProperty", "Start TC") or "")
        return frames, rate, start.replace(";", ":").replace(".", ":")

    first, second = read(original), read(proxy)
    return all(first) and first == second


def compare(session, folder, clip, file, known):
    """Imports a proxy for as long as it takes to look at it."""
    pool = session.pool
    if folder is None or not session.change(pool, "SetCurrentFolder", folder):
        return "refused"
    imported = session.change(pool, "ImportMedia", [file])
    if not imported:
        return "unreadable"
    same = is_same_media(clip, imported[0])
    # Resolve may give back a clip that a person had imported.
    new = [one for one in imported if bridge.need(one, "GetMediaId") not in known]
    if new:
        session.change(pool, "DeleteClips", new)
    return "same" if same else "different"


def attach_one(session, folder, order, known, link):
    clip, file = known.get(order["clip"]), order["file"]
    if clip is None or not bridge.same_path(bridge.clip_path(clip), order["path"]):
        return "changed"
    if bridge.call(clip, "GetClipProperty", "Proxy Media Path"):
        return "already"
    outcome = compare(session, folder, clip, file, known)
    if outcome != "same" or not link:
        return outcome
    session.change(clip, "LinkProxyMedia", file)
    linked = bridge.call(clip, "GetClipProperty", "Proxy Media Path")
    return "linked" if bridge.same_path(linked, file) else "refused"


def attach_proxies(resolve, request):
    """Compares proxies with their originals, and links those that are the same."""
    session = Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    deadline = time.monotonic() + request["seconds"]
    pool = bridge.pool_clips(session.project)
    clips = {bridge.need(clip, "GetMediaId"): clip for clip in pool}
    place = Place(session)
    outcomes = []
    try:
        folder = bin_of(session, [request["tag"]])
        for order in request["proxies"]:
            if outcomes and time.monotonic() > deadline:
                break
            outcomes.append(attach_one(session, folder, order, clips, request["link"]))
    finally:
        # With a job left, the timeline is the one that was just rendered: the
        # sweep that follows deletes the job first, then all the rest at once.
        if not attempt(jobs_of, session.project, request["tag"]):
            attempt(clean_pool, session, request["tag"], request["output"])
        place.restore(without=request["tag"])
    return {"state": "tried", "outcomes": outcomes}


COMMANDS = {
    "import_rushes": import_rushes,
    "list_rushes": list_rushes,
    "start_proxy": start_proxy,
    "follow_proxy": follow_proxy,
    "sweep_proxy": sweep_proxy,
    "attach_proxies": attach_proxies,
}


def handle(request):
    command = request.get("command")
    if command not in COMMANDS:
        raise bridge.BridgeError(bridge.FAILED, f"unknown command: {command}")
    return COMMANDS[command](bridge.connect(), request)


def main():
    bridge.answer(handle)


if __name__ == "__main__":
    main()

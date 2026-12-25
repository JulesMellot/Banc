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
# Resolve now and then gives no job, for no reason that shows, and one a
# second later.
JOB_SECONDS = 3
JOB_PAUSE = 0.5
UNMANAGED = "davinciYRGB"
# Left by cameras beside the clips, and made by programs: not rushes.
SKIPPED_FOLDERS = ("proxy", "sub", "thmbnl")
SEQUENCE = re.compile(r"^(.*)\[(\d+)-(\d+)\]([^/]*)$")
NUMBERED = re.compile(r"^(.*?)(\d+)([^\d/]*)$")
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
        return bridge.call(target, name, *args)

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
            if value is not None and attempt(bridge.call, value, "GetName") not in (None, without):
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
        self.files = set()
        self.sequences = {}
        for clip in bridge.pool_clips(project):
            path = inside(bridge.clip_path(clip) or "", roots)
            found = None if path is None else SEQUENCE.match(path)
            if found is not None:
                before, first, last, after = found.groups()
                span = (int(first), int(last))
                self.sequences.setdefault((before, after), []).append(span)
            elif path is not None:
                self.files.add(path)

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


def sort_entries(session, request, part, known):
    """What to give to Resolve, how much is there already, and the files it does not list."""
    roots = request["roots"]
    verified = {plain(path): path for path in part["files"]}
    skip = {plain(entry) for entry in request["skip"]}
    storage = bridge.need(session.resolve, "GetMediaStorage")
    wanted, already, read = [], 0, set()
    for path in media_entries(storage, part["folder"], part["deep"]):
        entry = inside(path, roots)
        files = [] if entry is None else files_of(entry)
        # Added beside the others by someone: Banc did not verify it.
        if not files or any(name not in verified for name in files):
            continue
        read.update(files)
        if known.has(entry):
            already += 1
        elif entry not in skip:
            wanted.append((entry, path))
    unread = [
        path
        for name, path in verified.items()
        # The proxies of rushes are linked to their clips, never imported.
        if name not in read and not (part["deep"] and "/proxy/" in name)
    ]
    return wanted, already, unread


def import_folder(session, part, wanted, deadline):
    """Gives entries to Resolve in the bin of their folder, for as long as there is time.

    Returns those it was given, None if Resolve does not make or open the bin.
    """
    folder = bin_of(session, part["bins"])
    if folder is None or not session.change(session.pool, "SetCurrentFolder", folder):
        return None
    storage = bridge.need(session.resolve, "GetMediaStorage")
    tried = []
    while len(tried) < len(wanted) and not (tried and time.monotonic() > deadline):
        batch = wanted[len(tried) : len(tried) + BATCH]
        session.change(storage, "AddItemListToMediaPool", [path for _, path in batch])
        tried += batch
    return tried


def import_rushes(resolve, request):
    """Adds the files of verified copies to their bins. Moves and deletes nothing."""
    session = Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    deadline = time.monotonic() + request["seconds"]
    if bridge.has(session.pool, "RefreshFolders"):
        # The bins that colleagues made.
        session.change(session.pool, "RefreshFolders")
    known = Known(session.project, request["roots"])
    already, unread, work = 0, [], []
    for part in request["folders"]:
        wanted, there, others = sort_entries(session, request, part, known)
        already += there
        unread += others
        if wanted:
            work.append((part, wanted))
    tried, later, more = [], [], False
    if work:
        place = Place(session)
        try:
            for part, wanted in work:
                if tried and time.monotonic() > deadline:
                    more = True
                    break
                given = import_folder(session, part, wanted, deadline)
                if given is None:
                    later.append(part["bins"])
                    continue
                tried += given
                more = more or len(given) < len(wanted)
        finally:
            place.restore()
    # What Resolve answers is not enough: the Media Pool is read again.
    known = Known(session.project, request["roots"])
    elsewhere = session.elsewhere()
    if elsewhere is not None:
        return {"state": elsewhere}
    refused = [entry for entry, _ in tried if not known.has(entry)]
    return {
        "state": "done",
        "imported": len(tried) - len(refused),
        "already": already,
        "refused": refused,
        "unread": {"count": len(unread), "names": unread[:NAMES_KEPT]},
        "later": later,
        "more": more,
    }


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
    """The clips whose file is in a `Rushes` folder. Changes nothing."""
    session = Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    clips = [
        describe_clip(clip)
        for clip in bridge.pool_clips(session.project)
        if "/rushes/" in plain(bridge.clip_path(clip) or "")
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

    The list of the jobs is compared before each new try, so as never to add
    two.
    """
    project = session.project
    before = bridge.render_jobs(project)
    known = [job["JobId"] for job in before or []]
    deadline = time.monotonic() + JOB_SECONDS
    tries = 0
    while True:
        tries += 1
        identifier = session.change(project, "AddRenderJob")
        if identifier:
            found = next((job for job in jobs_of(project, tag) if job["JobId"] == identifier), None)
            if found is None:
                # Nothing would tell it from a person's job later.
                session.change(project, "DeleteRenderJob", identifier)
            return found, tries
        now = bridge.render_jobs(project)
        if before is None or now is None:
            return None, tries
        new = [job for job in now if job["JobId"] not in known]
        if new:
            # Added after all, or by the person: only the tag tells.
            is_ours = len(new) == 1 and new[0].get("TimelineName") == tag
            return new[0] if is_ours else None, tries
        if time.monotonic() > deadline:
            return None, tries
        time.sleep(JOB_PAUSE)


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
        if session.change(session.project, "StartRendering", [found["JobId"]]):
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
    if ours is not None and jobs_of(project, tag):
        # The two jobs that are compared must come from the same timeline.
        session.change(project, "SetCurrentTimeline", ours)
        if has_preset(project, tag) and not put_settings_back(session, tag, output):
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

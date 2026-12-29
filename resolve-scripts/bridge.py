"""The bridge between Banc and DaVinci Resolve: one request, one JSON answer.

Run by `banc-session` through `banc_resolve::script`, never by a person. The
request is one line of JSON on standard input. The answer is one JSON object
on standard output, {"ok": ...} or {"error": {"kind": ..., "detail": ...}}.
docs/resolve-bridge.md describes both.
"""

import json
import os
import platform
import re
import sys
import time

# Kinds of errors, read by banc_resolve::script.
MODULE_MISSING = "module_missing"
MODULE_NOT_LOADED = "module_not_loaded"
NO_ANSWER = "no_answer"
REFUSED = "refused"
RENDERING = "rendering"
DIALOG = "dialog"
FAILED = "failed"

# Folders inside folders that Banc looks into, in Resolve's project manager.
FOLDER_DEPTH = 4
# The one setting that is not a project setting.
RENDER_FOLDER = "TargetDir"
# What a person may have given to a clip, compared as Resolve returns it.
CLIP_READS = ("GetClipColor", "GetFlagList", "GetMarkers", "GetMarkInOut")
CLIP_PROPERTIES = (
    "FPS",
    "PAR",
    "Start TC",
    "Data Level",
    "Alpha mode",
    "Input Color Space",
    "Input LUT",
)
# Clips that get another file between two comparisons.
LARGEST_GROUP = 50
# How long Resolve has to end a render it was told to stop: under a second on
# the ones that were measured.
STOP_SECONDS = 10
# How long the library may stay hidden without a render before Banc takes it for
# a dialog that waits: over a slow link, Resolve may need a moment to answer.
HIDDEN_SECONDS = 10
HIDDEN_PAUSE = 0.5
# Resolve makes no timeline with one of these in its name.
NOT_IN_A_TIMELINE_NAME = "/:"
# The video tracks that Banc makes for the drawings of a review, and their
# pictures. `banc_resolve::review::TRACK` and `banc_proto::review` are the same.
REVIEW_TRACK = "Banc review"
REVIEW_PICTURE = re.compile(
    r"/(?:03_)?graphics/banc review/(comment-\d+-\d+x\d+\.png)$", re.IGNORECASE | re.ASCII
)
# The file of a clip made from its proxy, in any layout of a project
# (`banc_proto::proxies`).
ON_PROXY = re.compile(
    r"(?:^|/)[0-9]*[ _-]*rush(?:e?s)?/(?:.*/)?proxy/[^/]+$", re.IGNORECASE | re.ASCII
)
# From the top, where to look for such a track during an observation.
REVIEW_DEPTH = 8
# Outcomes after which no other clip is tried.
STOPS = ("undone", "not_undone", "unchecked")


class BridgeError(Exception):
    """An error with a kind that Banc understands."""

    def __init__(self, kind, detail):
        super().__init__(detail)
        self.kind = kind
        self.detail = detail


def load_module():
    """Loads Resolve's scripting module, which loads its `fusionscript` library."""
    modules = os.path.join(os.environ.get("RESOLVE_SCRIPT_API", ""), "Modules")
    if not os.path.isfile(os.path.join(modules, "DaVinciResolveScript.py")):
        raise BridgeError(MODULE_MISSING, "DaVinciResolveScript.py is not where Resolve puts it")
    sys.path.append(modules)
    try:
        import DaVinciResolveScript  # noqa: PLC0415
    except Exception as error:
        raise BridgeError(MODULE_NOT_LOADED, f"{type(error).__name__}: {error}") from error
    return DaVinciResolveScript


def connect():
    """Returns the Resolve object. Resolve gives no reason when it does not answer."""
    resolve = load_module().scriptapp("Resolve")
    if resolve is None:
        raise BridgeError(NO_ANSWER, "Resolve does not answer")
    return resolve


def has(target, name):
    """True if this version of Resolve has this function."""
    return callable(getattr(target, name, None))


def call(target, name, *args):
    if not has(target, name):
        raise BridgeError(REFUSED, f"{name} does not exist in this Resolve")
    return getattr(target, name)(*args)


def need(target, name, *args):
    """Like `call`, for the functions that always have something to return."""
    value = call(target, name, *args)
    if value is None:
        raise BridgeError(REFUSED, f"{name} returned nothing")
    return value


def frame(target, name):
    """A frame number. Some versions of Resolve return a decimal number."""
    return int(need(target, name))


def optional_frame(target, name):
    value = call(target, name) if has(target, name) else None
    return None if value is None else int(value)


def clip_path(clip):
    """Path on this workstation, None for what is not a file (timeline, generator)."""
    return call(clip, "GetClipProperty", "File Path") or None


def pool_clips(project):
    """Every clip of the Media Pool, bin after bin."""
    folders = [need(need(project, "GetMediaPool"), "GetRootFolder")]
    while folders:
        folder = folders.pop()
        yield from call(folder, "GetClipList") or []
        folders.extend(call(folder, "GetSubFolderList") or [])


def new_clips(project, known, limit):
    """Clips whose identifier is not known, and whether some are left for the next call.

    Resolve has no "what changed" call: every identifier is read, but the
    properties of the new clips only.
    """
    seen = set(known)
    found = []
    for clip in pool_clips(project):
        identifier = need(clip, "GetMediaId")
        if identifier in seen:
            continue
        if len(found) == limit:
            return found, True
        seen.add(identifier)
        found.append({"id": identifier, "name": need(clip, "GetName"), "path": clip_path(clip)})
    return found, False


def timeline_items(timeline):
    items = []
    paths = {}
    for kind in ("video", "audio"):
        for index in range(1, int(need(timeline, "GetTrackCount", kind)) + 1):
            track = call(timeline, "GetItemListInTrack", kind, index) or []
            for item in sorted(track, key=lambda item: frame(item, "GetStart")):
                # None for a title, a generator or a transition.
                clip = call(item, "GetMediaPoolItem")
                identifier = None if clip is None else need(clip, "GetMediaId")
                if clip is not None and identifier not in paths:
                    paths[identifier] = clip_path(clip)
                items.append(
                    {
                        "track": kind,
                        "track_index": index,
                        "start": frame(item, "GetStart"),
                        "end": frame(item, "GetEnd"),
                        "source_start": optional_frame(item, "GetSourceStartFrame"),
                        "source_end": optional_frame(item, "GetSourceEndFrame"),
                        "clip": identifier,
                        "path": paths.get(identifier),
                    }
                )
    return items


def linked_audio(clip):
    """Sound files recorded apart and synchronized with this clip.

    Resolve documents the text of GetAudioMapping. Another form gives nothing.
    """
    if not has(clip, "GetAudioMapping"):
        return []
    try:
        tracks = json.loads(call(clip, "GetAudioMapping") or "{}")["linked_audio"].values()
        return [track["path"] for track in tracks if track.get("path")]
    except (AttributeError, KeyError, TypeError, ValueError):
        return []


def review_picture(clip):
    """The name of the picture of a drawing, None for any other clip.

    By its whole path, whatever system wrote it: only Banc writes there.
    """
    path = None if clip is None else clip_path(clip)
    found = REVIEW_PICTURE.search((path or "").replace("\\", "/"))
    return found and found.group(1).lower()


def review_shown(project):
    """The name of the open timeline if the drawings of a review show in it.

    A few reads, for the observation of each minute: by the name of the track,
    which is enough to warn someone and for nothing else.
    """
    timeline = call(project, "GetCurrentTimeline")
    if timeline is None or not has(timeline, "GetTrackName"):
        return None
    top = int(need(timeline, "GetTrackCount", "video"))
    for index in range(top, max(top - REVIEW_DEPTH, 0), -1):
        named = call(timeline, "GetTrackName", "video", index) == REVIEW_TRACK
        # Without an answer, it may show.
        if named and call(timeline, "GetIsTrackEnabled", "video", index) is not False:
            return need(timeline, "GetName")
    return None


def timeline_name_is_free(project, name):
    """Whether a timeline can be created with this name.

    With one that is taken, in any bin, Resolve shows a dialog and the call
    never returns. So this is asked before every creation of a timeline.
    """
    if not name or any(character in name for character in NOT_IN_A_TIMELINE_NAME):
        return False
    count = int(need(project, "GetTimelineCount"))
    timelines = (need(project, "GetTimelineByIndex", n) for n in range(1, count + 1))
    # In doubt, two names that only differ by case are the same.
    return all(need(one, "GetName").lower() != name.lower() for one in timelines)


def timelines_by_clip(project):
    """The timelines by the identifier of their clip in the Media Pool.

    Empty in a Resolve that does not link the two.
    """
    found = {}
    for index in range(1, int(need(project, "GetTimelineCount")) + 1):
        timeline = call(project, "GetTimelineByIndex", index)
        if timeline is None or not has(timeline, "GetMediaPoolItem"):
            continue
        clip = call(timeline, "GetMediaPoolItem")
        if clip is not None:
            found[need(clip, "GetMediaId")] = timeline
    return found


def timeline_sources(project, timeline):
    """The files a timeline uses, those of the timelines nested in it included.

    Only reads. The API has no function to look inside a compound or multicam
    clip, unless Resolve lists it among the timelines: the others are named.
    """
    paths = {}  # Keeps the order, without doubles.
    unopened = []
    generated = 0
    nested = None
    seen = set()
    waiting = [timeline]
    while waiting:
        current = waiting.pop()
        for kind in ("video", "audio"):
            for index in range(1, int(need(current, "GetTrackCount", kind)) + 1):
                for item in call(current, "GetItemListInTrack", kind, index) or []:
                    clip = call(item, "GetMediaPoolItem")
                    if clip is None:
                        generated += 1
                        continue
                    identifier = need(clip, "GetMediaId")
                    if identifier in seen:
                        continue
                    seen.add(identifier)
                    if review_picture(clip):
                        # A remark on the film, not one of its files.
                        continue
                    path = clip_path(clip)
                    paths.update(dict.fromkeys(([path] if path else []) + linked_audio(clip)))
                    if path:
                        continue
                    if nested is None:
                        nested = timelines_by_clip(project)
                    if identifier in nested:
                        waiting.append(nested[identifier])
                    else:
                        unopened.append(need(clip, "GetName"))
    return {
        "name": need(timeline, "GetName"),
        "paths": list(paths),
        "generated": generated,
        "unopened": unopened,
    }


def describe_timeline(project):
    timeline = call(project, "GetCurrentTimeline")
    if timeline is None:
        return None
    return {
        "id": need(timeline, "GetUniqueId"),
        "name": need(timeline, "GetName"),
        "items": timeline_items(timeline),
    }


def describe_database(database):
    """Type, name, and address if it is a server."""
    return {
        "type": database.get("DbType"),
        "name": database.get("DbName") or "",
        "address": database.get("IpAddress") or None,
    }


def is_rendering(project):
    """True only if Resolve says so. No answer is not a render."""
    if project is None or not has(project, "IsRenderingInProgress"):
        return False
    return call(project, "IsRenderingInProgress") is True


def library_now(manager):
    """The database Resolve is connected to, None while a render hides it.

    During a render Resolve answers nothing to GetCurrentDatabase, and does
    not save, import or change page either (docs/resolve-behavior.md). Without
    a render, the same silence that lasts is most likely a dialog that waits
    for a person. Banc never answers one.
    """
    deadline = time.monotonic() + HIDDEN_SECONDS
    while True:
        # Read first: the render may end between the two questions below.
        is_last = time.monotonic() > deadline
        database = call(manager, "GetCurrentDatabase")
        if database is not None:
            return describe_database(database)
        if is_rendering(call(manager, "GetCurrentProject")):
            return None
        if is_last:
            raise BridgeError(DIALOG, "the library is hidden, and nothing renders")
        time.sleep(HIDDEN_PAUSE)


def current_database(manager):
    """The database Resolve is connected to, for what needs to be sure of it."""
    database = library_now(manager)
    if database is None:
        raise BridgeError(RENDERING, "Resolve renders, and does not say which library is open")
    return database


def wait_for_end(project, seconds):
    """Waits until Resolve renders no more. False if it still does after this time."""
    deadline = time.monotonic() + seconds
    while is_rendering(project):
        if time.monotonic() > deadline:
            return False
        time.sleep(0.2)
    return True


def stop_rendering(project):
    """Stops the render. Resolve says nothing, and goes on for a moment."""
    call(project, "StopRendering")
    return wait_for_end(project, STOP_SECONDS)


def is_shared(database):
    """True for a PostgreSQL server that is not on this workstation's usual addresses.

    127.0.0.2 is Banc's tunnel to the team's server. Without an address, the
    database counts as local. `Database::is_shared` says the same in Rust.
    """
    local = (None, "127.0.0.1", "localhost", "::1")
    return database["type"] == "PostgreSQL" and database["address"] not in local


def observe(resolve, request):
    """State of Resolve, its database, the open project, its new clips and current timeline.

    A project of a local database is the user's own business: unless the
    request allows it, nothing about it is read, only that there is one.
    During a render the database is None, and the only project that is told is
    the one the caller had seen in the team's library before.
    """
    manager = need(resolve, "GetProjectManager")
    for _ in range(2):
        answer = look(resolve, manager, request)
        if answer is not None:
            return answer
        # The render ended during the reading: the library can be told now.
    raise BridgeError(REFUSED, "renders started and ended during the call")


def may_be_told(database, identifier, request):
    """Whether the open project may be read."""
    if request.get("local_projects"):
        return True
    if database is None:
        return identifier == request.get("team_project")
    return is_shared(database)


def look(resolve, manager, request):
    """One observation. None if a render that hid the library ended meanwhile."""
    database = library_now(manager)
    answer = {
        "resolve": {
            "product": need(resolve, "GetProductName"),
            "version": need(resolve, "GetVersionString"),
        },
        "database": database,
        "project": None,
        "project_withheld": False,
        "clips": [],
        "more_clips": False,
        "timeline": None,
        "renders": None,
        "review_shown": None,
    }
    project = call(manager, "GetCurrentProject")
    if project is None:
        if database is None:
            raise BridgeError(REFUSED, "the project was closed during the call")
        return answer
    identifier = need(project, "GetUniqueId")
    if not may_be_told(database, identifier, request):
        answer["project_withheld"] = True
        return answer
    answer["project"] = {"id": identifier, "name": need(project, "GetName")}
    wanted = request.get("clips")
    if wanted is not None:
        known = wanted["known"] if wanted["project"] == identifier else []
        answer["clips"], answer["more_clips"] = new_clips(project, known, wanted["limit"])
    if request.get("timeline"):
        answer["timeline"] = describe_timeline(project)
    if request.get("renders") is not None:
        try:
            answer["renders"] = render_queue(project, request["renders"])
        except (BridgeError, TypeError, ValueError):
            # An unknown form: the rest of the answer does not depend on it.
            answer["renders"] = None
        try:
            answer["review_shown"] = review_shown(project)
        except (BridgeError, TypeError, ValueError):
            # Only there to warn someone.
            answer["review_shown"] = None
    # The user may have opened another project, or another database, during
    # the reading. A render that started meanwhile hides the database, but the
    # project is still the one of before.
    now = library_now(manager)
    if database is None and now is not None:
        return None
    if now not in (None, database):
        raise BridgeError(REFUSED, "another database was opened during the call")
    current = call(manager, "GetCurrentProject")
    if current is None or call(current, "GetUniqueId") != identifier:
        raise BridgeError(REFUSED, "another project was opened during the call")
    return answer


def render_jobs(project):
    """The render queue as Resolve lists it, oldest first. None if it does not say."""
    listed = call(project, "GetRenderJobList") if has(project, "GetRenderJobList") else None
    if isinstance(listed, dict):
        # Old versions number the entries of their lists.
        listed = [listed[key] for key in sorted(listed)]
    if not isinstance(listed, (list, tuple)):
        return None
    return [job for job in listed if isinstance(job, dict) and job.get("JobId")]


def is_on_proxy(path):
    return ON_PROXY.search((path or "").replace("\\", "/")) is not None


def count_on_proxies(project, name):
    """How many clips of a timeline are on their proxies. None if nobody can tell."""
    count = int(need(project, "GetTimelineCount"))
    timelines = (need(project, "GetTimelineByIndex", n) for n in range(1, count + 1))
    timeline = next((one for one in timelines if need(one, "GetName") == name), None)
    if timeline is None:
        return None
    return sum(map(is_on_proxy, timeline_sources(project, timeline)["paths"]))


def describe_render(project, job, counted):
    """One job. The text of its status is translated: it is never read.

    Its timeline is read once, as soon as it renders: a clip may get its
    original before the end. `counted` has the jobs of which it was read, None
    if nobody wants to know.
    """
    status = call(project, "GetRenderJobStatus", job["JobId"])
    status = status if isinstance(status, dict) else {}
    percent = status.get("CompletionPercentage")
    folder, name = job.get("TargetDir"), job.get("OutputFilename")
    took = status.get("TimeTakenToRenderInMs")
    on_proxies = None
    if counted is not None and percent and str(job["JobId"]) not in counted:
        try:
            on_proxies = count_on_proxies(project, job.get("TimelineName"))
        except (BridgeError, TypeError, ValueError):
            # Only there to warn someone.
            on_proxies = None
    return {
        "id": str(job["JobId"]),
        "timeline": str(job.get("TimelineName") or ""),
        "path": os.path.join(folder, name) if folder and name else None,
        "percent": None if percent is None else max(0, min(100, int(percent))),
        "failed": bool(status.get("Error")),
        "took_ms": None if took is None else max(0, int(took)),
        "on_proxies": on_proxies,
    }


def render_queue(project, wanted):
    """What the queue holds, and whether Resolve renders. Only reads.

    Every job is listed by one call, but the state of each one takes another:
    it is asked for the jobs that are not known to be finished, the last
    ones first. None if this Resolve does not tell.
    """
    jobs = render_jobs(project)
    if jobs is None or not has(project, "IsRenderingInProgress"):
        return None
    finished = set(wanted["finished"])
    asked = [job for job in jobs if str(job["JobId"]) not in finished]
    asked = asked[-wanted["limit"] :]
    counted = wanted.get("counted")
    return {
        "rendering": is_rendering(project),
        "queue": [str(job["JobId"]) for job in jobs],
        "jobs": [describe_render(project, job, counted) for job in asked],
    }


def database_host(database):
    """The address without PostgreSQL's port, None if Resolve gives no address."""
    address = (database["address"] or "").strip()
    if address.endswith(":5432"):
        address = address[: -len(":5432")]
    return address or None


def same_library(database, wanted):
    """True, False, or None when only the address is missing to tell.

    `Database::is` says the same in Rust.
    """
    if (database["type"], database["name"]) != (wanted["type"], wanted["name"]):
        return False
    host = database_host(database)
    return None if host is None else host == database_host(wanted)


def find_library(manager, wanted):
    """The entry of Resolve's list for this library, and whether another may be it.

    The names of the other libraries are the user's own business: they are
    compared here, and go nowhere.
    """
    doubt = same_library(current_database(manager), wanted) is None
    for entry in call(manager, "GetDatabaseList") or []:
        same = same_library(describe_database(entry), wanted)
        if same:
            return entry, False
        doubt = doubt or same is None
    return None, doubt


def project_names(manager):
    return call(manager, "GetProjectListInCurrentFolder") or []


def folders(manager, depth=0):
    """Goes through the folders of the project manager. Gives the names of the
    projects of each one, while Resolve is in it."""
    if depth == 0 and has(manager, "GotoRootFolder"):
        call(manager, "GotoRootFolder")
    yield project_names(manager)
    if depth == FOLDER_DEPTH or not has(manager, "GetFolderListInCurrentFolder"):
        return
    for folder in call(manager, "GetFolderListInCurrentFolder") or []:
        if call(manager, "OpenFolder", folder):
            yield from folders(manager, depth + 1)
            if not call(manager, "GotoParentFolder"):
                raise BridgeError(REFUSED, "GotoParentFolder failed")


def is_in_library(manager, name):
    """Looks where Resolve is first, so as not to move it for nothing."""
    return name in project_names(manager) or any(name in names for names in folders(manager))


def is_blank(project):
    """No timeline and no clip."""
    if int(need(project, "GetTimelineCount")) > 0:
        return False
    return next(pool_clips(project), None) is None


def keep_open(manager, agreed):
    """Why the open project must stay open, None if Banc may leave it.

    Resolve starts with a project that has no name yet. Nobody made it, and
    asking to save it would show a dialog: it counts as no project as long as
    it holds nothing. `World::leave` says the same in Rust.
    """
    project = call(manager, "GetCurrentProject")
    if project is None:
        return None
    saved = is_in_library(manager, need(project, "GetName"))
    if not saved and is_blank(project):
        return None
    if not agreed:
        return "project_open"
    if not saved:
        return "project_not_saved"
    if not call(manager, "SaveProject"):
        # Says so if it is a dialog that waits.
        current_database(manager)
        return "project_not_saved"
    return None


def join(resolve, request):
    """Connects Resolve to the team's library if it is declared. Returns where that stands."""
    manager = need(resolve, "GetProjectManager")
    wanted = request["library"]
    how = request["how"]
    if same_library(current_database(manager), wanted):
        return "joined"
    entry, doubt = find_library(manager, wanted)
    if entry is None:
        return "unrecognized" if doubt else "not_declared"
    if how == "look":
        return "not_selected"
    # SetCurrentDatabase closes the open project, whichever library it is in.
    kept = keep_open(manager, how == "close_project")
    if kept is not None:
        return kept
    # The entry as Resolve gave it, whatever its fields are.
    call(manager, "SetCurrentDatabase", entry)
    joined = same_library(current_database(manager), wanted)
    return "joined" if joined else "not_selected"


class Library:
    """The team's library, checked again before each change.

    During a render nobody can check it: every question fails with RENDERING.
    """

    def __init__(self, manager, wanted):
        self.manager = manager
        self.wanted = wanted

    def is_open(self):
        return same_library(current_database(self.manager), self.wanted) is True

    def change(self, name, *args):
        """Like `call`, for what opens, creates or closes a project."""
        if not self.is_open():
            raise BridgeError(REFUSED, "another library was opened during the call")
        return self.unless_hidden(call(self.manager, name, *args))

    def unless_hidden(self, answer):
        """The answer of a change. A no is only one if Resolve still answers:
        with a dialog open, or in a render, it refuses everything."""
        if not answer:
            current_database(self.manager)
        return answer

    def open_id(self):
        project = call(self.manager, "GetCurrentProject")
        return None if project is None else need(project, "GetUniqueId")


def opened(project, created=False):
    found = {"id": need(project, "GetUniqueId"), "name": need(project, "GetName")}
    return {"state": "opened", "project": found, "created": created}


def find_project(library, target, seconds):
    """Opens the project with this identifier.

    Resolve only opens by name, and gives the identifier of the open project
    only. After the projects with the known name, the others are opened one
    after the other until the time is over: nothing is changed in them. Unless
    Resolve refused one with the known name: it is probably the right one, in
    use by a colleague, and the others may be in use too.
    """
    manager = library.manager
    deadline = time.monotonic() + seconds
    looked_at = None  # Opened by this search.
    refused = False
    for same_name in (True, False):
        if refused:
            break
        for names in folders(manager):
            candidates = [name for name in names if (name == target["name"]) == same_name]
            # A new name often keeps a part of the old one.
            for name in sorted(candidates, key=lambda name: target["name"] not in name):
                if not same_name and time.monotonic() > deadline:
                    break
                if looked_at is not None and library.open_id() != looked_at:
                    raise BridgeError(REFUSED, "another project was opened during the call")
                project = library.change("LoadProject", name)
                if project is None:
                    refused = refused or same_name
                    if library.open_id() != looked_at:
                        looked_at = None
                    continue
                looked_at = need(project, "GetUniqueId")
                if looked_at == target["id"]:
                    return opened(project)
    if looked_at is not None and library.open_id() == looked_at:
        library.change("CloseProject", need(manager, "GetCurrentProject"))
    return {"state": "not_loaded" if refused else "not_found"}


def new_project(library, name):
    """Creates the project, or opens the one that already has this name."""
    manager = library.manager
    for names in folders(manager):
        if name in names:
            project = library.change("LoadProject", name)
            return {"state": "not_loaded"} if project is None else opened(project)
    if has(manager, "GotoRootFolder"):
        call(manager, "GotoRootFolder")
    project = library.change("CreateProject", name)
    if project is not None:
        # In the library at once, for the others.
        library.change("SaveProject")
        return opened(project, created=True)
    # Someone else may have just created it.
    project = library.change("LoadProject", name)
    return {"state": "not_loaded"} if project is None else opened(project)


def open_project(resolve, request):
    """Opens or creates a project of the team's library, and of no other."""
    manager = need(resolve, "GetProjectManager")
    library = Library(manager, request["library"])
    target = request["target"]
    leave = request["leave"]
    if not library.is_open():
        return {"state": "other_library"}
    agreed = leave["how"] == "agreed"
    project = call(manager, "GetCurrentProject")
    if project is not None:
        identifier = need(project, "GetUniqueId")
        if target["kind"] == "known":
            if identifier == target["id"]:
                return opened(project)
        elif need(project, "GetName") == target["name"]:
            return opened(project)
        agreed = agreed or (leave["how"] == "only" and leave["id"] == identifier)
    kept = keep_open(manager, agreed)
    if kept is not None:
        return {"state": kept}
    if target["kind"] == "known":
        return find_project(library, target, request["search_seconds"])
    return new_project(library, target["name"])


def same_setting(found, wanted):
    """`banc_resolve::settings::same` says the same in Rust."""
    found = "" if found is None else str(found)
    if found.replace("\\", "/").rstrip("/") == wanted.replace("\\", "/").rstrip("/"):
        return True
    try:
        return abs(float(found) - float(wanted)) < 1e-6  # noqa: PLR2004
    except ValueError:
        return False


def system_of(folder):
    """The system a folder belongs to, by the way it is written.

    `banc_resolve::settings::system_of` says the same in Rust.
    """
    folder = folder.replace("\\", "/")
    drive = folder[:1].isascii() and folder[:1].isalpha() and folder[1:3] == ":/"
    if drive or folder.startswith("//"):
        return "windows"
    if folder.startswith(("/Users/", "/Volumes/")):
        return "macos"
    return "linux" if folder.startswith("/") else None


def is_foreign(found, wanted):
    """True if `found` is a folder of another system than `wanted`."""
    systems = system_of("" if found is None else str(found)), system_of(wanted)
    return None not in systems and systems[0] != systems[1]


def apply_setting(project, key, value, keep=False):
    """Gives a setting its value, and tells what Resolve made of it."""
    if key == RENDER_FOLDER:
        accepted = call(project, "SetRenderSettings", {RENDER_FOLDER: value})
        return "accepted" if accepted else "refused"
    before = call(project, "GetSetting", key)
    if same_setting(before, value):
        return "applied"
    if keep and is_foreign(before, value):
        return "kept"
    call(project, "SetSetting", key, value)
    after = call(project, "GetSetting", key)
    if same_setting(after, value):
        return "applied"
    if after != before and before is not None:
        # Neither the old value nor the wanted one.
        call(project, "SetSetting", key, before)
    return "refused"


def set_up(resolve, request):
    """Gives the open project its settings, then its name if it is new."""
    manager = need(resolve, "GetProjectManager")
    library = Library(manager, request["library"])

    def is_open():
        return library.is_open() and library.open_id() == request["project"]

    if not is_open():
        return {"state": "other_project"}
    project = need(manager, "GetCurrentProject")
    provisional = need(project, "GetName") == request["provisional"]
    new = provisional and is_blank(project)
    results = []
    for setting in (request["first"] if new else []) + request["always"]:
        if not is_open():
            return {"state": "other_project"}
        try:
            keep = setting["key"] in request["keep"]
            outcome = apply_setting(project, setting["key"], setting["value"], keep)
        except BridgeError:
            outcome = "refused"
        results.append({"key": setting["key"], "outcome": outcome})
    # Last: the provisional name says that the settings remain to be made.
    named = new or (provisional and request["imported"])
    if named and not is_in_library(manager, request["name"]):
        if not is_open():
            return {"state": "other_project"}
        call(project, "SetName", request["name"])
    if not is_open():
        return {"state": "other_project"}
    library.change("SaveProject")
    return {"state": "done", "name": need(project, "GetName"), "settings": results}


def places_of(manager, name):
    """How many projects of the library have this name. Ends in the first folder."""
    found = [names.count(name) for names in folders(manager)]
    if has(manager, "GotoRootFolder"):
        call(manager, "GotoRootFolder")
    return sum(found)


def go_to(manager, name):
    """Leaves Resolve in the folder of the project manager that has this name."""
    return name in project_names(manager) or any(name in names for names in folders(manager))


def export_project(resolve, request):
    """Writes a project of the team's library to a file. Opens and closes nothing.

    Resolve exports by name, and gives the identifier of the open project
    only. A closed one is exported if its name is there once: the caller saw
    the identifier and the name together while it was open.
    """
    manager = need(resolve, "GetProjectManager")
    library = Library(manager, request["library"])
    if not library.is_open():
        return {"state": "other_library"}
    name = request["name"]
    current = call(manager, "GetCurrentProject")
    open_name = None if current is None else need(current, "GetName")
    if library.open_id() == request["project"]:
        name = open_name
        if request["save"] and not library.change("SaveProject"):
            return {"state": "not_saved"}
    elif open_name == name:
        # Another project has this name now.
        return {"state": "not_found"}
    if places_of(manager, name) != 1 or not go_to(manager, name):
        return {"state": "not_found"}
    path = request["file"]
    exported = library.change("ExportProject", name, path, True)
    if has(manager, "GotoRootFolder"):
        call(manager, "GotoRootFolder")
    # What Resolve says is not enough: the file must be there.
    if exported and os.path.isfile(path) and os.path.getsize(path) > 0:
        return {"state": "exported", "name": name}
    return {"state": "not_exported"}


def import_project(resolve, request):
    """Adds the project of a file to the team's library, under a name nobody has."""
    manager = need(resolve, "GetProjectManager")
    library = Library(manager, request["library"])
    if not library.is_open():
        return {"state": "other_library"}

    def all_names():
        return [name for names in folders(manager) for name in names]

    before = all_names()
    name = next((name for name in request["names"] if name not in before), None)
    if name is None:
        return {"state": "no_name"}
    if has(manager, "GotoRootFolder"):
        call(manager, "GotoRootFolder")
    library.change("ImportProject", request["file"], name)
    if not library.is_open():
        return {"state": "other_library"}
    # Read back, whatever Resolve answered: it may have chosen another name.
    after = all_names()
    if name in after:
        return {"state": "imported", "name": name}
    new = [one for one in after if one not in before]
    return {"state": "imported", "name": new[0]} if len(new) == 1 else {"state": "not_imported"}


def sources(resolve, request):
    """The files of the current timeline, in one project of the team's library."""
    manager = need(resolve, "GetProjectManager")
    library = Library(manager, request["library"])
    if not library.is_open():
        return {"state": "other_library"}
    if library.open_id() != request["project"]:
        return {"state": "other_project"}
    project = need(manager, "GetCurrentProject")
    timeline = call(project, "GetCurrentTimeline")
    if timeline is None:
        return {"state": "no_timeline"}
    found = timeline_sources(project, timeline)
    # The person may have gone elsewhere during the reading.
    if not library.is_open() or library.open_id() != request["project"]:
        return {"state": "other_project"}
    return dict(found, state="timeline")


def same_path(found, wanted):
    """True for two ways to write a path. Resolve may change the separators."""
    if not found or not wanted:
        return False
    if found.replace("\\", "/") == wanted.replace("\\", "/"):
        return True
    try:
        return os.path.samefile(found, wanted)
    except OSError:
        return False


def items_of(project, identifiers):
    """The items of these clips in every timeline of the project, with their track."""
    for index in range(1, int(need(project, "GetTimelineCount")) + 1):
        timeline = need(project, "GetTimelineByIndex", index)
        for kind in ("video", "audio"):
            for track in range(1, int(need(timeline, "GetTrackCount", kind)) + 1):
                for item in call(timeline, "GetItemListInTrack", kind, track) or []:
                    clip = call(item, "GetMediaPoolItem")
                    identifier = None if clip is None else need(clip, "GetMediaId")
                    if identifier in identifiers:
                        yield timeline, kind, track, identifier, item


def uses_of(project, identifiers, extra=None):
    """Where these clips sit in every timeline of the project.

    `extra` tells what else to compare of an item, as a text.
    """
    found = []
    for timeline, kind, track, identifier, item in items_of(project, identifiers):
        name = need(timeline, "GetUniqueId")
        start, end = frame(item, "GetStart"), frame(item, "GetEnd")
        first = optional_frame(item, "GetSourceStartFrame")
        last = optional_frame(item, "GetSourceEndFrame")
        where = (name, kind, track, identifier, start, end)
        more = "" if extra is None else extra(item)
        found.append((*where, str(first), str(last), more))
    return sorted(found)


def given_to(clip):
    """What a person may have given to a clip, and could lose with its file."""
    reads = {name: call(clip, name) for name in CLIP_READS if has(clip, name)}
    properties = {name: call(clip, "GetClipProperty", name) for name in CLIP_PROPERTIES}
    metadata = (call(clip, "GetMetadata") if has(clip, "GetMetadata") else None) or {}
    return {
        "reads": reads,
        "properties": properties,
        "metadata": {name for name, value in metadata.items() if value},
        "name": need(clip, "GetName"),
    }


def has_lost(before, after, file):
    """True if something given to the clip is not there any more.

    Without a name of its own, a clip has the name of its file, which changes.
    """
    named = before["name"] != file.replace("\\", "/").rsplit("/", 1)[-1]
    return (
        before["reads"] != after["reads"]
        or before["properties"] != after["properties"]
        or not before["metadata"] <= after["metadata"]
        or (named and before["name"] != after["name"])
    )


def why_not_replaced(clip, order):
    """What a clip that must be left alone is, None for one that can be replaced."""
    source, target, wanted = order["from"], order["to"], order.get("proxy")
    path = None if clip is None else clip_path(clip)
    if same_path(path, target):
        return "already"
    if path != source:
        return "changed"
    proxy = call(clip, "GetClipProperty", "Proxy Media Path")
    if linked_audio(clip) or (proxy and (wanted is None or proxy != wanted["from"])):
        return "attached"
    files = [target]
    if not order.get("offline"):
        files.append(source)
    if proxy and wanted["to"] is not None:
        files.append(wanted["to"])
    return None if all(os.path.isfile(file) for file in files) else "file_missing"


class Change:
    """A clip that gets another file, and what tells that it lost nothing."""

    def __init__(self, clip, order):
        self.clip, self.order = clip, order
        self.identifier = order["id"]
        self.given = given_to(clip)
        self.proxy = call(clip, "GetClipProperty", "Proxy Media Path") or None

    def use(self, path, proxy):
        """Resolve may drop the proxy with the file. It is linked again if so."""
        call(self.clip, "ReplaceClip", path)
        if proxy and not self.has_proxy(proxy):
            call(self.clip, "LinkProxyMedia", proxy)

    def has_proxy(self, proxy):
        return same_path(call(self.clip, "GetClipProperty", "Proxy Media Path"), proxy)

    def go(self):
        self.use(self.order["to"], self.order["proxy"]["to"] if self.proxy else None)

    def go_back(self):
        self.use(self.order["from"], self.proxy)

    def is_on(self, path, proxy):
        try:
            return (
                same_path(clip_path(self.clip), path)
                and (proxy is None or self.has_proxy(proxy))
                and not has_lost(self.given, given_to(self.clip), self.order["from"])
            )
        except Exception:
            # What cannot be compared is not as before.
            return False

    def is_done(self):
        return self.is_on(self.order["to"], self.order["proxy"]["to"] if self.proxy else None)

    def is_as_before(self):
        return self.is_on(self.order["from"], self.proxy)


class Timelines:
    """Where all the clips of a request sit, compared after each change."""

    def __init__(self, project, identifiers, extra=None):
        self.project, self.identifiers, self.extra = project, identifiers, extra
        self.uses = uses_of(project, identifiers, extra)

    def moved(self):
        """The clips that do not sit where they did. All of them in doubt."""
        try:
            now = uses_of(self.project, self.identifiers, self.extra)
        except Exception:
            return self.identifiers
        return {use[3] for use in set(now) ^ set(self.uses)} if now != self.uses else set()


def do_all(steps, is_open):
    """False as soon as another project is open: nothing more is done there."""
    for step in steps:
        if not is_open():
            return False
        step()
    return is_open()


def replace_together(changes, is_open, timelines):
    """Gives several clips their files, then compares once.

    Gives the outcome of each, or None if something moved and everything is
    as before again: the clips are then to be tried one by one. The list
    ends at the clip that did not come back.
    """
    if not do_all([change.go for change in changes], is_open):
        return ["unchecked"]
    # What Resolve answers is not enough: everything is read again.
    if not timelines.moved():
        done = [change.is_done() for change in changes]
        if all(one or change.is_as_before() for one, change in zip(done, changes)):
            return ["replaced" if one else "refused" for one in done]
    wrong = [change.go_back for change in changes if not change.is_as_before()]
    if not do_all(wrong, is_open):
        return ["unchecked"]
    moved = timelines.moved()
    lost = [
        number
        for number, change in enumerate(changes)
        if change.identifier in moved or not change.is_as_before()
    ]
    if lost or moved:
        # The others before it are back on their file.
        return ["refused"] * min(lost, default=0) + ["not_undone"]
    return ["undone"] if len(changes) == 1 else None


def replace_clip(project, clip, order, is_open, timelines=None):
    """Gives a clip another file, and its own again if anything moved."""
    return (
        why_not_replaced(clip, order)
        or (
            replace_together(
                [Change(clip, order)], is_open, timelines or Timelines(project, {order["id"]})
            )[0]
        )
    )


def replace_group(clips, orders, is_open, timelines):
    """The outcomes of these orders, up to one that stops everything."""
    outcomes = [why_not_replaced(clips.get(order["id"]), order) for order in orders]
    waiting = [number for number, outcome in enumerate(outcomes) if outcome is None]
    if not waiting:
        return outcomes
    if not is_open():
        return ["changed" if outcome is None else outcome for outcome in outcomes]
    changes = [Change(clips[orders[number]["id"]], orders[number]) for number in waiting]
    found = replace_together(changes, is_open, timelines)
    if found is None:
        found = []
        for change in changes:
            found += replace_together([change], is_open, timelines)
            if found[-1] in STOPS:
                break
    for number, outcome in zip(waiting, found):
        outcomes[number] = outcome
    # The clips after the one that stopped were not tried, or are back.
    return outcomes if len(found) == len(waiting) else outcomes[: waiting[len(found) - 1] + 1]


def replace_clips(resolve, request):
    """Points clips of the open project at other files. Saves nothing.

    All the timelines are read after each group, which takes as long for one
    clip as for fifty. The first clip is alone and each group is twice as
    large as the one before: a Resolve that moves something shows it on few
    clips.
    """
    manager = need(resolve, "GetProjectManager")
    library = Library(manager, request["library"])
    if not library.is_open():
        return {"state": "other_library"}

    def is_open():
        try:
            return library.is_open() and library.open_id() == request["project"]
        except BridgeError as error:
            if error.kind not in (RENDERING, DIALOG):
                raise
            # The person started a render between two clips, or a dialog
            # waits: nothing more can be changed, nor compared.
            return False

    if library.open_id() != request["project"]:
        return {"state": "other_project"}
    project = need(manager, "GetCurrentProject")
    deadline = time.monotonic() + request["seconds"]
    wanted = {order["id"] for order in request["clips"]}
    clips = {}
    for clip in pool_clips(project):
        identifier = need(clip, "GetMediaId")
        if identifier in wanted:
            clips[identifier] = clip
    timelines = Timelines(project, wanted)
    outcomes = []
    orders, size = request["clips"], 1
    while len(outcomes) < len(orders):
        if outcomes and (time.monotonic() > deadline or not is_open()):
            # The clips that were not tried have no outcome.
            break
        group = orders[len(outcomes) : len(outcomes) + size]
        outcomes += replace_group(clips, group, is_open, timelines)
        if outcomes[-1] in STOPS:
            break
        size = min(2 * size, LARGEST_GROUP)
    return {"state": "tried", "outcomes": outcomes}


def probe():
    """Whether this Python loads Resolve's module. Does not talk to Resolve."""
    load_module()
    return {"python": platform.python_version()}


COMMANDS = {
    "observe": observe,
    "join": join,
    "open": open_project,
    "set_up": set_up,
    "export": export_project,
    "import": import_project,
    "sources": sources,
    "replace": replace_clips,
}


def handle(request):
    command = request.get("command")
    if command == "probe":
        return probe()
    if command in COMMANDS:
        return COMMANDS[command](connect(), request)
    raise BridgeError(FAILED, f"unknown command: {command}")


def describe_error(error):
    """Without the path that an OSError carries."""
    if isinstance(error, OSError):
        return f"{type(error).__name__}: {error.strerror}"
    return f"{type(error).__name__}: {error}"


def text_only(value):
    """Replaces the lone surrogates of an undecodable file name, which are not valid JSON."""
    if isinstance(value, str):
        return value.encode("utf-8", "replace").decode("utf-8")
    if isinstance(value, dict):
        return {key: text_only(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [text_only(item) for item in value]
    return value


def answer(handler):
    """Reads the request, writes the answer, and ends the process."""
    # Resolve's library may write to standard output: keep it for the answer.
    output = os.dup(1)
    os.dup2(2, 1)
    try:
        result = {"ok": handler(json.loads(sys.stdin.buffer.readline().decode("utf-8")))}
    except BridgeError as error:
        result = {"error": {"kind": error.kind, "detail": error.detail}}
    except Exception as error:
        result = {"error": {"kind": FAILED, "detail": describe_error(error)}}
    with os.fdopen(output, "wb") as stream:
        stream.write(json.dumps(text_only(result)).encode("ascii") + b"\n")
    sys.stderr.flush()
    # Without unloading Resolve's library, which has nothing left to do here.
    os._exit(0)


def main():
    answer(handle)


if __name__ == "__main__":
    main()

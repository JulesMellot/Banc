"""The bridge between Banc and DaVinci Resolve: one request, one JSON answer.

Run by `banc-session` through `banc_resolve::script`, never by a person. The
request is one line of JSON on standard input. The answer is one JSON object
on standard output, {"ok": ...} or {"error": {"kind": ..., "detail": ...}}.
docs/resolve-bridge.md describes both.
"""

import json
import os
import platform
import sys

# Kinds of errors, read by banc_resolve::script.
MODULE_MISSING = "module_missing"
MODULE_NOT_LOADED = "module_not_loaded"
NO_ANSWER = "no_answer"
REFUSED = "refused"
FAILED = "failed"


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


def current_database(manager):
    """The database Resolve is connected to."""
    return describe_database(need(manager, "GetCurrentDatabase"))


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
    """
    manager = need(resolve, "GetProjectManager")
    answer = {
        "resolve": {
            "product": need(resolve, "GetProductName"),
            "version": need(resolve, "GetVersionString"),
        },
        "database": current_database(manager),
        "project": None,
        "project_withheld": False,
        "clips": [],
        "more_clips": False,
        "timeline": None,
    }
    project = call(manager, "GetCurrentProject")
    if project is None:
        return answer
    if not (is_shared(answer["database"]) or request.get("local_projects")):
        answer["project_withheld"] = True
        return answer
    identifier = need(project, "GetUniqueId")
    answer["project"] = {"id": identifier, "name": need(project, "GetName")}
    wanted = request.get("clips")
    if wanted is not None:
        known = wanted["known"] if wanted["project"] == identifier else []
        answer["clips"], answer["more_clips"] = new_clips(project, known, wanted["limit"])
    if request.get("timeline"):
        answer["timeline"] = describe_timeline(project)
    # The user may have opened another project, or another database, during
    # the reading.
    if current_database(manager) != answer["database"]:
        raise BridgeError(REFUSED, "another database was opened during the call")
    current = call(manager, "GetCurrentProject")
    if current is None or call(current, "GetUniqueId") != identifier:
        raise BridgeError(REFUSED, "another project was opened during the call")
    return answer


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
    if call(manager, "GetCurrentProject") is not None:
        if how != "close_project":
            return "project_open"
        if not call(manager, "SaveProject"):
            return "project_not_saved"
    # The entry as Resolve gave it, whatever its fields are.
    call(manager, "SetCurrentDatabase", entry)
    joined = same_library(current_database(manager), wanted)
    return "joined" if joined else "not_selected"


def probe():
    """Whether this Python loads Resolve's module. Does not talk to Resolve."""
    load_module()
    return {"python": platform.python_version()}


def handle(request):
    command = request.get("command")
    if command == "probe":
        return probe()
    if command == "observe":
        return observe(connect(), request)
    if command == "join":
        return join(connect(), request)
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

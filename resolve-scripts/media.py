"""Everything that a project uses, for one that is brought into Banc.

The part of the bridge that reads the whole Media Pool, and that has Resolve
say whether a file is the one a clip was made from (docs/resolve-bridge.md).
"""

import time

import bridge
import rushes


def text_of(clip, name):
    return str(bridge.call(clip, "GetClipProperty", name) or "").strip()


def signs_of(clip, exact):
    """What Resolve reads in the file of a clip, or read before it went away.

    What is empty or zero is unknown.
    """
    numbers = [rushes.number(text_of(clip, name)) for name in ("Frames", "FPS")]
    # A drop frame is written `;` or `:`.
    start = text_of(clip, "Start TC").replace(";", ":").replace(".", ":")
    found = [*numbers, start]
    if exact:
        found.append(text_of(clip, "Resolution"))
    return found


def media_of(project):
    """The clips of the Media Pool, whatever the timelines do with them."""
    nested = bridge.timelines_by_clip(project)
    count = int(bridge.need(project, "GetTimelineCount"))
    timelines = [bridge.need(project, "GetTimelineByIndex", n) for n in range(1, count + 1)]
    # For a Resolve that does not link a timeline and its clip.
    names = {bridge.need(one, "GetName") for one in timelines} if not nested else set()
    clips = []
    made = []
    for clip in bridge.pool_clips(project):
        path, name = bridge.clip_path(clip), bridge.need(clip, "GetName")
        identifier = bridge.need(clip, "GetMediaId")
        if path:
            clips.append(
                {
                    "id": identifier,
                    "name": name,
                    "path": path,
                    "proxy": text_of(clip, "Proxy Media Path") or None,
                    "sounds": bridge.linked_audio(clip),
                }
            )
        elif identifier not in nested and name not in names:
            # Its type is translated: nobody can tell a compound clip from a
            # Fusion one or a generator.
            made.append(name)
    return {"clips": clips, "made": made, "timelines": count}


def list_media(resolve, request):
    session = rushes.Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    found = media_of(session.project)
    # The person may have gone elsewhere during the reading.
    return {"state": session.elsewhere() or "listed", **found}


def clean(session, tag, files):
    """Deletes the bin of this tag, with the files that were in it to be compared."""
    pool = session.pool
    root = bridge.need(pool, "GetRootFolder")
    for folder in bridge.call(root, "GetSubFolderList") or []:
        if bridge.need(folder, "GetName") != tag:
            continue
        ours = [
            clip
            for clip in bridge.call(folder, "GetClipList") or []
            if any(bridge.same_path(bridge.clip_path(clip), file) for file in files)
        ]
        if ours:
            session.change(pool, "DeleteClips", ours)
        if not (bridge.call(folder, "GetClipList") or bridge.call(folder, "GetSubFolderList")):
            session.change(pool, "SetCurrentFolder", root)
            session.change(pool, "DeleteFolders", [folder])


def compare_one(session, folder, clip, order, known):
    if clip is None or not bridge.same_path(bridge.clip_path(clip), order["path"]):
        return "changed"
    pool = session.pool
    if folder is None or not session.change(pool, "SetCurrentFolder", folder):
        return "refused"
    imported = session.change(pool, "ImportMedia", [order["file"]])
    if not imported:
        return "unreadable"
    first, second = signs_of(clip, order["exact"]), signs_of(imported[0], order["exact"])
    # Resolve may give back a clip that a person had imported.
    new = [one for one in imported if bridge.need(one, "GetMediaId") not in known]
    if new:
        session.change(pool, "DeleteClips", new)
    pairs = list(zip(first, second))
    if any(one and other and one != other for one, other in pairs):
        return "different"
    return "same" if all(one and other for one, other in pairs) else "unknown"


def compare_files(session, request):
    """Imports each file for as long as it takes to look at it."""
    deadline = time.monotonic() + request["seconds"]
    tag, files = request["tag"], [order["file"] for order in request["files"]]
    place = rushes.Place(session)
    outcomes = []
    # Of a call that was cut.
    rushes.attempt(clean, session, tag, files)
    pool = bridge.pool_clips(session.project)
    clips = {bridge.need(clip, "GetMediaId"): clip for clip in pool}
    try:
        folder = rushes.bin_of(session, [tag])
        for order in request["files"]:
            if outcomes and time.monotonic() > deadline:
                break
            outcomes.append(compare_one(session, folder, clips.get(order["clip"]), order, clips))
    finally:
        rushes.attempt(clean, session, tag, files)
        place.restore(without=tag)
    return outcomes


def compare_media(resolve, request):
    session = rushes.Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    return {"state": "compared", "outcomes": compare_files(session, request)}


COMMANDS = {"list_media": list_media, "compare_media": compare_media}


def handle(request):
    command = request.get("command")
    if command not in COMMANDS:
        raise bridge.BridgeError(bridge.FAILED, f"unknown command: {command}")
    return COMMANDS[command](bridge.connect(), request)


def main():
    bridge.answer(handle)


if __name__ == "__main__":
    main()

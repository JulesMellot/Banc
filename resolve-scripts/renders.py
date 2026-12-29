"""Renders a timeline of a temporary project, for someone who asked for it.

The part of the bridge behind the render queue of the team
(docs/render-queue.md). Banc restores a published version under a name that
nobody else uses, which starts with TAG. Only a project with such a name is
ever rendered, closed without being saved, or deleted. The names of timelines
and presets are compared with those that Resolve lists, and nothing else.
"""

import bridge
import review
import rushes

# `banc_resolve::renders::TAG` is the same.
TAG = "Banc render "
# Resolve calls it "Single clip".
ONE_FILE = 1


def timelines_of(project):
    count = int(bridge.need(project, "GetTimelineCount"))
    return [bridge.need(project, "GetTimelineByIndex", n) for n in range(1, count + 1)]


def presets_of(project):
    """The names of the render presets, whatever the form of the list."""
    names = []
    for preset in bridge.call(project, "GetRenderPresetList") or []:
        found = preset.values() if isinstance(preset, dict) else [preset]
        names += [name for name in found if isinstance(name, str)]
    return names


def files_to_render(project, timeline):
    """More than needed when a clip cannot be opened, rather than one too few."""
    found = bridge.timeline_sources(project, timeline)
    if not found["unopened"]:
        return found["paths"]
    paths = dict.fromkeys(found["paths"])
    for clip in bridge.pool_clips(project):
        path = bridge.clip_path(clip)
        paths.update(dict.fromkeys(([path] if path else []) + bridge.linked_audio(clip)))
    return list(paths)


def look(resolve, request):
    """The timelines and the presets of the open project. Changes nothing."""
    session = rushes.Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    timelines = timelines_of(session.project)
    current = bridge.call(session.project, "GetCurrentTimeline")
    found = {
        "state": "found",
        "timelines": [bridge.need(one, "GetName") for one in timelines],
        "current": None if current is None else bridge.need(current, "GetName"),
        "presets": presets_of(session.project),
        "sources": None,
    }
    if request["timeline"] is not None and found["timelines"].count(request["timeline"]) == 1:
        timeline = timelines[found["timelines"].index(request["timeline"])]
        found["sources"] = files_to_render(session.project, timeline)
    elsewhere = session.elsewhere()
    return {"state": elsewhere} if elsewhere else found


def prepare(session, request):
    """The description of the job to start, or why there is none."""
    project = session.project
    wanted = [
        one for one in timelines_of(project) if bridge.need(one, "GetName") == request["timeline"]
    ]
    if len(wanted) != 1:
        return "timeline"
    if request["preset"] not in presets_of(project):
        return "preset"
    if not review.hide(session, timelines_of(project)):
        return "review"
    session.change(project, "SetCurrentTimeline", wanted[0])
    current = bridge.call(project, "GetCurrentTimeline")
    if current is None or bridge.need(current, "GetName") != request["timeline"]:
        return "refused"
    settings = {
        "SelectAllFrames": True,
        "TargetDir": request["folder"],
        "CustomName": request["file"],
    }
    if not (
        session.change(project, "LoadRenderPreset", request["preset"])
        and session.change(project, "SetCurrentRenderMode", ONE_FILE)
        and session.change(project, "SetRenderSettings", settings)
    ):
        return "refused"
    # The version may hold jobs of its author: only the one that is plainly
    # ours is started.
    job = rushes.add_job(session, request["timeline"])
    return job if job is not None and rushes.is_target(job, request["folder"]) else "refused"


def reload(session):
    """Closes the project and opens it again. None if Resolve did not."""
    name = bridge.need(session.project, "GetName")
    if not session.change(session.manager, "CloseProject", session.project):
        return False
    if not bridge.go_to(session.manager, name):
        return False
    session.library.change("LoadProject", name)
    return session.enter() is None


def start(resolve, request):
    """Starts the render of one timeline, in a temporary project and no other."""
    session = rushes.Session(resolve, request)
    if session.is_hidden():
        return {"state": "not_started", "reason": "rendering"}
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    if not bridge.need(session.project, "GetName").startswith(TAG):
        raise bridge.BridgeError(bridge.REFUSED, "this project is not Banc's")
    if bridge.is_rendering(session.project):
        return {"state": "not_started", "reason": "rendering"}
    if request["reload"] and not reload(session):
        return {"state": "not_started", "reason": "not_reloaded"}
    found = prepare(session, request)
    if isinstance(found, dict):
        ready = rushes.settle(session)
        if ready and session.change(session.project, "StartRendering", [found["JobId"]]):
            return {"state": "started", "job": found["JobId"]}
        found = "refused"
    return {"state": "not_started", "reason": found}


def close(library, project, request, hidden):
    """Closes a temporary project, and loses what it holds. Its render is
    stopped first. Gives why it stays open, None once it is closed.
    """
    identifier = bridge.need(project, "GetUniqueId")
    # Without a library to check, the name alone is not enough.
    by_name = request["id"] is None and not hidden
    if not by_name and request["id"] != identifier:
        return "kept"
    if not request["close"]:
        return "open"
    if bridge.is_rendering(project) and not bridge.stop_rendering(project):
        return "kept"
    if not library.is_open():
        return "other_library"
    if library.open_id() == identifier:
        library.change("CloseProject", project)
    return "kept" if library.open_id() == identifier else None


def remove(resolve, request):
    """Deletes a temporary project of the team's library, and no other project.

    Nothing but its render is touched before Resolve says that this library
    is open.
    """
    name = request["name"]
    if not name.startswith(TAG) or name == TAG:
        raise bridge.BridgeError(bridge.REFUSED, "this project is not Banc's")
    manager = bridge.need(resolve, "GetProjectManager")
    library = bridge.Library(manager, request["library"])
    hidden = bridge.library_now(manager) is None
    if not hidden and not library.is_open():
        return {"state": "other_library"}
    project = bridge.call(manager, "GetCurrentProject")
    was_open = project is not None and bridge.need(project, "GetName") == name
    if hidden and not was_open:
        raise bridge.BridgeError(bridge.RENDERING, "Resolve renders another project")
    why_open = close(library, project, request, hidden) if was_open else None
    return {"state": why_open} if why_open else delete(library, name, was_open)


def delete(library, name, was_open):
    manager = library.manager
    places = bridge.places_of(manager, name)
    if places == 0:
        return {"state": "absent"}
    if places > 1 or not bridge.go_to(manager, name):
        return {"state": "kept"}
    library.change("DeleteProject", name)
    # What Resolve answers is not enough: the library is read again.
    left = bridge.places_of(manager, name)
    return {"state": "kept"} if left else {"state": "removed", "was_open": was_open}


def leave(resolve, _request):
    """Closes Resolve if no project is open. Never saves nor closes one."""
    manager = bridge.need(resolve, "GetProjectManager")
    # Fails while a dialog waits: Resolve would not close.
    bridge.library_now(manager)
    if bridge.keep_open(manager, False) is not None:
        return {"state": "project_open"}
    bridge.call(resolve, "Quit")
    return {"state": "quitting"}


COMMANDS = {
    "look_at_renders": look,
    "start_render": start,
    "remove_project": remove,
    "quit": leave,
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

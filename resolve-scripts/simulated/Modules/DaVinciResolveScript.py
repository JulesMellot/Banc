"""Stands in for Resolve's scripting module in the tests of the bridge.

It shows what Banc believes about Resolve, not what Resolve does: only
`banc-session bridge-check` on a real one tells that. The world is the JSON
of `banc_resolve::fake::World`, in the file BANC_SIMULATED_WORLD. Changes are
written back to it, and each changing call is added to `<file>.calls`.

BANC_SIMULATED_FAULT adds what only a script can meet: `not_loadable`,
`noise`, `crash`, `project_switched`, `database_switched`, `unsaved`,
`timeline_moves`, `created_by_another`, `library_leaves`,
`project_leaves`.
"""

import json
import os
import shutil
import sys
import time
import uuid

PATH = os.environ["BANC_SIMULATED_WORLD"]
FAULT = os.environ.get("BANC_SIMULATED_FAULT")
FRAMES_PER_SECOND = 24
TIMELINE_START = 86400

with open(PATH, encoding="utf-8") as world_file:
    WORLD = json.load(world_file)

if FAULT == "not_loadable":
    raise ImportError("Could not locate module dependencies")


def changed(name):
    with open(PATH, "w", encoding="utf-8") as file:
        json.dump(WORLD, file)
    with open(PATH + ".calls", "a", encoding="utf-8") as file:
        file.write(name + "\n")


class Remote:
    """Like Resolve's objects, has no error for a function that does not exist."""

    def __init__(self, data, project=None):
        self.data = data
        self.project = project

    def __getattr__(self, name):
        return None

    def GetName(self):
        return self.data["name"]

    def GetUniqueId(self):
        return self.data["id"]


def bins(folder):
    yield folder
    for child in folder["bins"]:
        yield from bins(child)


def find_clip(project, identifier):
    for folder in bins(project["root"]):
        for clip in folder["clips"]:
            if clip["id"] == identifier:
                return clip
    return None


def duration_of(path):
    """Frames, from the size: enough to see that a file changed."""
    return os.path.getsize(path) // 4000 if os.path.exists(path) else 0


class Clip(Remote):
    GetUniqueId = None

    def GetMediaId(self):
        return self.data["id"]

    def GetClipProperty(self, name):
        path = self.data["path"] or ""
        return {
            "File Path": path,
            "Duration": str(self.data.get("duration", 0)),
            "Proxy Media Path": self.data.get("proxy") or "",
        }.get(name, "")

    def GetAudioMapping(self):
        linked = self.data.get("linked_audio", [])
        tracks = {str(n): {"channels": 2, "path": path} for n, path in enumerate(linked, 1)}
        return json.dumps({"embedded_audio_channels": 2, "linked_audio": tracks})

    def GetClipColor(self):
        return self.data.get("color") or ""

    def SetClipColor(self, color):
        self.data["color"] = color
        changed("SetClipColor")
        return True

    def GetMarkers(self):
        return self.data.get("markers", {})

    def AddMarker(self, frame, color, name, note, duration):
        marker = {"color": color, "name": name, "note": note, "duration": duration}
        self.data.setdefault("markers", {})[str(frame)] = marker
        changed("AddMarker")
        return True

    def GetMetadata(self):
        return {"File Name": self.data["name"], "Scene": "12"}

    def ReplaceClip(self, path):
        fault = WORLD.get("replace_fault")
        if fault == "refuses":
            return False
        home = self.data.setdefault("home", self.data["path"])
        self.data["path"] = path
        self.data["duration"] = duration_of(path)
        if FAULT == "timeline_moves" or fault in ("moves", "moves_for_good"):
            back = fault == "moves" and path == home
            for timeline in self.project["timelines"]:
                for item in timeline["items"]:
                    if item["clip"] == self.data["id"]:
                        item["end"] += -1 if back else 1
        if fault == "loses_color":
            self.data["color"] = None
        if FAULT == "project_leaves":
            WORLD["current_project"] = None
        changed("ReplaceClip")
        return True

    def LinkProxyMedia(self, path):
        self.data["proxy"] = path
        changed("LinkProxyMedia")
        return True


class Folder(Remote):
    GetUniqueId = None

    def GetClipList(self):
        return [Clip(clip, self.project) for clip in self.data["clips"]]

    def GetSubFolderList(self):
        return [Folder(child, self.project) for child in self.data["bins"]]


class Item(Remote):
    def GetName(self):
        return "item"

    def GetStart(self):
        # Some versions return a decimal number.
        return float(self.data["start"])

    def GetEnd(self):
        return float(self.data["end"])

    def __getattr__(self, name):
        field = {"GetSourceStartFrame": "source_start", "GetSourceEndFrame": "source_end"}.get(name)
        if field is None or self.data[field] is None:
            return None
        return lambda: self.data[field]

    def GetMediaPoolItem(self):
        clip = find_clip(self.project, self.data["clip"])
        return None if clip is None else Clip(clip, self.project)


class Timeline(Remote):
    def GetMediaPoolItem(self):
        for folder in bins(self.project["root"]):
            for clip in folder["clips"]:
                if clip.get("timeline") == self.data["id"]:
                    return Clip(clip, self.project)
        return None

    def CreateCompoundClip(self, items, info):
        clip = {"id": str(uuid.uuid4()), "name": info["name"], "path": None}
        self.project["root"]["clips"].append(clip)
        for item in items:
            item.data["clip"] = clip["id"]
        changed("CreateCompoundClip")
        return items[0]

    def of_kind(self, kind):
        return [item for item in self.data["items"] if item["track"] == kind]

    def GetTrackCount(self, kind):
        return max([item["track_index"] for item in self.of_kind(kind)], default=0)

    def GetItemListInTrack(self, kind, index):
        found = [item for item in self.of_kind(kind) if item["track_index"] == index]
        return [Item(item, self.project) for item in found]


class MediaPool(Remote):
    GetUniqueId = None

    def GetRootFolder(self):
        return Folder(self.project["root"], self.project)

    def ImportMedia(self, paths):
        clips = []
        for path in paths:
            folder, name = os.path.split(path)
            proxy = os.path.join(folder, "Proxy", name)
            clip = {
                "id": str(uuid.uuid4()),
                "name": name,
                "path": path,
                "duration": duration_of(path),
                "proxy": proxy if os.path.exists(proxy) else "",
            }
            self.project["root"]["clips"].append(clip)
            clips.append(Clip(clip, self.project))
        changed("ImportMedia")
        return clips

    def CreateTimelineFromClips(self, name, clips):
        items = []
        start = TIMELINE_START
        for clip in clips:
            length = max(clip.data.get("duration", 0), FRAMES_PER_SECOND)
            items.append(
                {
                    "track": "audio" if clip.data["name"].endswith(".wav") else "video",
                    "track_index": 1,
                    "start": start,
                    "end": start + length,
                    "source_start": 0,
                    "source_end": length,
                    "clip": clip.data["id"],
                }
            )
            start += length
        timeline = {"id": str(uuid.uuid4()), "name": name, "items": items}
        self.project["timelines"].append(timeline)
        # A timeline is also a clip of the Media Pool, without a path.
        clip = {"id": str(uuid.uuid4()), "name": name, "path": None, "timeline": timeline["id"]}
        self.project["root"]["clips"].append(clip)
        changed("CreateTimelineFromClips")
        return Timeline(timeline, self.project)


class Project(Remote):
    render = {}

    def GetTimelineCount(self):
        return len(self.data["timelines"])

    def GetTimelineByIndex(self, index):
        return Timeline(self.data["timelines"][index - 1], self.data)

    def SetName(self, name):
        if any(one["name"] == name for one in WORLD["projects"]):
            return False
        self.data["name"] = name
        changed("SetName")
        return True

    def GetSetting(self, name):
        return self.data["settings"].get(name, "")

    def SetSetting(self, name, value):
        # As the documentation says, only text.
        if not isinstance(value, str) or name in WORLD["fixed_settings"]:
            return False
        self.data["settings"][name] = value
        changed("SetSetting")
        return True

    def GetMediaPool(self):
        return MediaPool(self.data, self.data)

    def GetCurrentTimeline(self):
        for timeline in self.data["timelines"]:
            if timeline["id"] == self.data["current_timeline"]:
                return Timeline(timeline, self.data)
        return None

    def SetCurrentTimeline(self, timeline):
        self.data["current_timeline"] = timeline.data["id"]
        changed("SetCurrentTimeline")
        return True

    def GetRenderCodecs(self, _format):
        return {"Apple ProRes 422 Proxy": "ProRes422P", "DNxHR LB": "DNxHRLB"}

    def SetCurrentRenderFormatAndCodec(self, name, codec):
        self.render["format"] = {"format": name, "codec": codec}
        return True

    def GetCurrentRenderFormatAndCodec(self):
        return self.render.get("format")

    def SetCurrentRenderMode(self, _mode):
        return True

    def SetRenderSettings(self, settings):
        if "TargetDir" in WORLD["fixed_settings"]:
            return False
        self.render["settings"] = settings
        if len(settings) == 1:
            # Not during the self-test, which gives more of them.
            self.data["settings"].update(settings)
            changed("SetRenderSettings")
        return True

    def AddRenderJob(self):
        return "job"

    def StartRendering(self, _jobs):
        source = self.GetCurrentTimeline().data["items"][0]["clip"]
        target = os.path.join(self.render["settings"]["TargetDir"], "render.mov")
        shutil.copyfile(find_clip(self.data, source)["path"], target)
        return True

    def IsRenderingInProgress(self):
        return False

    def GetRenderJobStatus(self, _job):
        # The status is translated by Resolve: French here, on purpose.
        return {"JobStatus": "Terminer", "CompletionPercentage": 100}


class ProjectManager(Remote):
    GetName = None
    GetUniqueId = None
    reads = 0
    libraries = 0
    # Where Resolve is in its project manager.
    folder = ""

    def here(self):
        listed = (item for item in WORLD["projects"] if item["saved"])
        return [item for item in listed if item["folder"] == ProjectManager.folder]

    def by_name(self, name):
        return next((item for item in self.here() if item["name"] == name), None)

    def GetFolderListInCurrentFolder(self):
        if ProjectManager.folder:
            return []
        return sorted({item["folder"] for item in WORLD["projects"] if item["folder"]})

    def OpenFolder(self, name):
        if name not in self.GetFolderListInCurrentFolder():
            return False
        ProjectManager.folder = name
        return True

    def GotoRootFolder(self):
        ProjectManager.folder = ""
        return True

    def GotoParentFolder(self):
        return bool(ProjectManager.folder) and self.GotoRootFolder()

    def GetCurrentProject(self):
        self.reads += 1
        if FAULT == "project_switched" and self.reads > 1:
            return None
        for project in WORLD["projects"]:
            if project["id"] == WORLD["current_project"]:
                return Project(project)
        return None

    def SaveProject(self):
        if FAULT == "unsaved" or WORLD["unsaved"]:
            return False
        changed("SaveProject")
        return True

    def CreateProject(self, name):
        if self.by_name(name):
            return None
        project = {
            "id": str(uuid.uuid4()),
            "name": name,
            "folder": ProjectManager.folder,
            "saved": True,
            "locked": False,
            "settings": {},
            "root": {"name": "Master", "clips": [], "bins": []},
            "timelines": [],
            "current_timeline": None,
        }
        WORLD["projects"].append(project)
        if FAULT == "created_by_another":
            changed("CreatedByAnother")
            return None
        WORLD["current_project"] = project["id"]
        changed("CreateProject")
        return Project(project)

    def CloseProject(self, project):
        if WORLD["current_project"] != project.data["id"]:
            return False
        WORLD["current_project"] = None
        changed("CloseProject")
        return True

    def LoadProject(self, name):
        project = self.by_name(name)
        if project is None or project["locked"]:
            return None
        WORLD["current_project"] = project["id"]
        WORLD["opened"].append(project["id"])
        changed("LoadProject")
        return Project(project)

    def DeleteProject(self, name):
        project = self.by_name(name)
        if project is None or project["id"] == WORLD["current_project"]:
            return False
        WORLD["projects"].remove(project)
        changed("DeleteProject")
        return True

    def ExportProject(self, name, path, _with_stills_and_luts=True):
        project = self.by_name(name)
        if project is None or WORLD["no_export"]:
            return False
        with open(path, "w", encoding="utf-8") as file:
            json.dump(project, file)
        return True

    def ImportProject(self, path, name=None):
        with open(path, encoding="utf-8") as file:
            project = json.load(file)
        name = name or project["name"]
        if self.by_name(name) or WORLD["no_import"]:
            return False
        project.update(id=str(uuid.uuid4()), name=name, folder=ProjectManager.folder)
        WORLD["projects"].append(project)
        changed("ImportProject")
        return True

    def GetProjectListInCurrentFolder(self):
        return [project["name"] for project in self.here()]

    def describe(self, database):
        described = {"DbType": database["type"], "DbName": database["name"]}
        # P1 saw no address for a local database.
        if database["address"] is not None:
            described["IpAddress"] = database["address"]
        return described

    def GetDatabaseList(self):
        return [self.describe(item) for item in [WORLD["database"], *WORLD["other_databases"]]]

    def SetCurrentDatabase(self, wanted):
        # Documented to close the open project.
        WORLD["current_project"] = None
        found = False
        for index, database in enumerate(WORLD["other_databases"]):
            if self.describe(database) == wanted and not WORLD["library_unreachable"]:
                WORLD["other_databases"][index] = WORLD["database"]
                WORLD["database"] = database
                found = True
                break
        found = found or self.describe(WORLD["database"]) == wanted
        changed("SetCurrentDatabase")
        return found

    def GetCurrentDatabase(self):
        described = self.describe(WORLD["database"])
        if FAULT == "database_switched" and self.reads > 0:
            described["DbName"] = "another"
        # The person goes to another library after the first look.
        self.libraries += 1
        if FAULT == "library_leaves" and self.libraries > 1:
            described["DbName"] = "another"
        return described


class Resolve(Remote):
    GetName = None
    GetUniqueId = None

    def GetProductName(self):
        return WORLD["product"]

    def GetVersionString(self):
        return WORLD["version"]

    def GetProjectManager(self):
        return None if WORLD["fault"] == "refuses" else ProjectManager({})

    def GetCurrentPage(self):
        return "edit"

    def OpenPage(self, _page):
        return True


def scriptapp(_name):
    if FAULT == "noise":
        # As a native library does, below Python's own output.
        os.write(1, b"library loaded\n")
    if FAULT == "crash":
        sys.stderr.write("a native library crashed\n")
        sys.stderr.flush()
        os._exit(134)
    if WORLD["fault"] == "hangs":
        time.sleep(600)
    if WORLD["fault"] == "scripting_disabled":
        return None
    return Resolve({})

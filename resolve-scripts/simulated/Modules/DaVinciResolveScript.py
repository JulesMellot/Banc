"""Stands in for Resolve's scripting module in the tests of the bridge.

It shows what Banc believes about Resolve, not what Resolve does: only
`banc-session bridge-check` on a real one tells that. The world is the JSON
of `banc_resolve::fake::World`, in the file BANC_SIMULATED_WORLD. Changes are
written back to it, and each changing call is added to `<file>.calls`.

BANC_SIMULATED_FAULT adds what only a script can meet: `not_loadable`,
`noise`, `crash`, `project_switched`, `database_switched`, `unsaved`,
`timeline_moves`, `created_by_another`, `library_leaves`,
`project_leaves`, `silent_library`, `render_starts` and `render_ends` (while
the bridge reads), `job_added_in_silence`, `status_lost`, and `cut_after:<n>`,
which ends the script right after its n-th change, `leaves_after:<n>`, when
the person opens another project, `moves_after:<n>`, when they open the first
level of the Media Pool, or `dialog_with:<name>`, when Resolve shows an error in
a dialog during this change.

A media file may be a JSON object with its properties (`fake::Media`).

While it renders, it answers as measured on real ones (the table of
docs/resolve-behavior.md): no library, no page, nothing saved nor imported,
until a stop is really over. Any other change ends the script with an error:
nobody knows what Resolve does then, so Banc must not ask for it.

A dialog that waits for a person hides the library in the same way, without a
render, and the call that opened it never returns. Any change then ends the
script with an error too.
"""

import json
import os
import re
import shutil
import sys
import time
import uuid

PATH = os.environ["BANC_SIMULATED_WORLD"]
FAULT = os.environ.get("BANC_SIMULATED_FAULT")
FRAMES_PER_SECOND = 24
TIMELINE_START = 86400
COMPLETE = 100
IMAGES = (".dpx", ".png", ".jpg")
MEDIA = (*IMAGES, ".mov", ".mp4", ".mxf", ".wav")
CHANGES = []
# What may change during a render.
OF_A_RENDER = ("StartRendering", "StopRendering", "Rendered")
# How many times `IsRenderingInProgress` still says yes after a stop, and one.
LOOKS_TO_STOP = 3

with open(PATH, encoding="utf-8") as world_file:
    WORLD = json.load(world_file)

if FAULT == "not_loadable":
    raise ImportError("Could not locate module dependencies")


def rendering():
    return WORLD["rendering"] is not None


def hidden():
    """What a render and a dialog have in common."""
    return rendering() or WORLD["dialog"]


def open_dialog(name):
    """The call never returns: nobody answers."""
    WORLD["dialog"] = True
    write_world()
    with open(PATH + ".calls", "a", encoding="utf-8") as file:
        file.write(name + "\n")
    time.sleep(600)


def write_world():
    with open(PATH, "w", encoding="utf-8") as file:
        json.dump(WORLD, file)


def changed(name):
    if WORLD["dialog"]:
        sys.stderr.write(f"{name} was called while a dialog waits\n")
        sys.stderr.flush()
        os._exit(7)
    if rendering() and name not in OF_A_RENDER:
        sys.stderr.write(f"{name} was called during a render\n")
        sys.stderr.flush()
        os._exit(7)
    CHANGES.append(name)
    if FAULT == f"leaves_after:{len(CHANGES)}":
        WORLD["current_project"] = "another"
    if FAULT == f"moves_after:{len(CHANGES)}":
        ProjectManager({}).GetCurrentProject().data["current_bin"] = ""
    if FAULT == f"dialog_with:{name}":
        WORLD["dialog"] = True
        WORLD["rendering"] = None
    write_world()
    with open(PATH + ".calls", "a", encoding="utf-8") as file:
        file.write(name + "\n")
    if FAULT == f"cut_after:{len(CHANGES)}":
        os._exit(9)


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


def media_of(path):
    """What Resolve reads in a file."""
    found = {"frames": 0, "fps": 24.0, "start": "00:00:00:00", "width": 1920, "height": 1080}
    sequence = re.search(r"\[(\d+)-(\d+)\]", path or "")
    if sequence:
        found["frames"] = int(sequence.group(2)) - int(sequence.group(1)) + 1
    elif path and os.path.isfile(path):
        found["frames"] = duration_of(path)
        with open(path, "rb") as file:
            content = file.read()
        if content.startswith(b"{"):
            found.update(json.loads(content))
    return found


def current_bin(project):
    wanted = project.get("current_bin", "")
    return next((one for one in bins(project["root"]) if one["name"] == wanted), project["root"])


def numbered(images):
    """The path of an image sequence given by its pattern."""
    pattern = re.search(r"%0(\d)d", images["FilePath"])
    first, last = (f"{images[name]:0{pattern.group(1)}d}" for name in ("StartIndex", "EndIndex"))
    return images["FilePath"].replace(pattern.group(), f"[{first}-{last}]")


def add_media(project, paths):
    """Into the current bin. A locked one takes nothing."""
    if WORLD["bins_locked"]:
        return []
    clips = []
    for path in (file if isinstance(file, str) else numbered(file) for file in paths):
        folder, name = os.path.split(path)
        if name in WORLD["unreadable"]:
            continue
        proxy = os.path.join(folder, "Proxy", name)
        clip = {
            "id": str(uuid.uuid4()),
            "name": name,
            "path": path,
            "duration": duration_of(path),
            "proxy": proxy if os.path.exists(proxy) else None,
        }
        current_bin(project)["clips"].append(clip)
        clips.append(Clip(clip, project))
    return clips


class MediaStorage(Remote):
    GetName = None
    GetUniqueId = None

    def GetSubFolderList(self, folder):
        found = (os.path.join(folder, name) for name in os.listdir(folder))
        return [path for path in found if os.path.isdir(path)]

    def GetFileList(self, folder):
        """The images of a sequence are listed one by one. Only media are."""
        media = (name for name in sorted(os.listdir(folder)) if name.lower().endswith(MEDIA))
        paths = (os.path.join(folder, name) for name in media)
        return [path for path in paths if not os.path.isdir(path)]

    def AddItemListToMediaPool(self, paths):
        if hidden():
            return None
        project = ProjectManager({}).GetCurrentProject()
        clips = add_media(project.data, paths)
        changed("AddItemListToMediaPool")
        return clips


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
            **self.media(),
        }.get(name, "")

    def media(self):
        if not self.data["path"]:
            return {}
        media = media_of(self.data["path"])
        if "remembered" in self.data and not os.path.exists(self.data["path"]):
            # Resolve remembers what it read before the file went away.
            media = {"frames": 0, "fps": "", "start": "", "width": 0, "height": 0}
            media.update(self.data["remembered"])
        return {
            "Frames": str(media["frames"]),
            "FPS": media["fps"],
            "Start TC": media["start"],
            "Resolution": f"{media['width']}x{media['height']}" if media["width"] else "",
            "Input LUT": media.get("lut", ""),
            "Input Color Space": media.get("color_space", ""),
            "PAR": media.get("par", "Square"),
            "Audio Ch": str(media.get("sound") or ""),
        }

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

    def GetFlagList(self):
        return list(self.data.get("flags", []))

    def AddFlag(self, color):
        self.data["flags"] = [*self.data.get("flags", []), color]
        changed("AddFlag")
        return True

    def ClearFlags(self, color):
        self.data["flags"] = [flag for flag in self.data.get("flags", []) if flag != color]
        changed("ClearFlags")
        return True

    def GetMarkers(self):
        return self.data.get("markers", {})

    def AddMarker(self, frame, color, name, note, duration):
        marker = {"color": color, "name": name, "note": note, "duration": duration}
        self.data.setdefault("markers", {})[str(frame)] = marker
        changed("AddMarker")
        return True

    def GetMetadata(self):
        read = media_of(self.data["path"]).get("metadata", {}) if self.data["path"] else {}
        return {"File Name": self.data["name"], **read, **self.data.get("metadata", {})}

    def SetMetadata(self, names, value=None):
        """With a dictionary, or a name and a value."""
        given = names if isinstance(names, dict) else {names: value}
        if any(name in WORLD.get("unknown_metadata", []) for name in given):
            return False
        self.data.setdefault("metadata", {}).update(given)
        changed("SetMetadata")
        return True

    def give(self, name, path, proxy):
        """Another file, with what goes wrong when it is asked to."""
        fault = WORLD.get("replace_fault")
        if WORLD.get("fault_clip") not in (None, self.data["id"]):
            fault = None
        if fault == "refuses" or not os.path.isfile(path):
            return False
        home = self.data.setdefault("home", self.data["path"])
        self.data["path"] = path
        self.data["duration"] = duration_of(path)
        self.data["proxy"] = proxy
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
        changed(name)
        return True

    def ReplaceClip(self, path):
        # Nobody knows whether Resolve keeps the proxy.
        return self.give("ReplaceClip", path, None)

    def LinkProxyMedia(self, path):
        self.data["proxy"] = path
        changed("LinkProxyMedia")
        return True

    def UnlinkProxyMedia(self):
        self.data["proxy"] = None
        changed("UnlinkProxyMedia")
        return True

    @property
    def LinkFullResolutionMedia(self):
        """Of Resolve 20. What it does to the clip is a guess."""
        if WORLD.get("no_full_link"):
            return None
        return lambda path: self.give("LinkFullResolutionMedia", path, self.data["path"])


class Folder(Remote):
    def GetUniqueId(self):
        """The bins of the tests have one name each."""
        return "bin " + self.data["name"]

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

    def GetProperty(self):
        return {"Pan": 0.0, "Scaling": 0, **(WORLD.get("framing") or {})}

    def SetProperty(self, _name, _value):
        return True

    def GetNumNodes(self):
        return 2 if WORLD.get("graded") else 1


class Timeline(Remote):
    def GetSetting(self, name):
        own = self.data.get("settings", {})
        return own.get(name, self.project["settings"].get(name, ""))

    def SetSetting(self, name, value):
        if not isinstance(value, str) or name in WORLD["fixed_settings"]:
            return False
        self.data.setdefault("settings", {})[name] = value
        changed("Timeline.SetSetting")
        return True

    def SetStartTimecode(self, _timecode):
        changed("SetStartTimecode")
        return True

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

    @property
    def montage(self):
        """`fake::Montage`, what a timeline has besides its items."""
        found = self.project.get("montages", {}).get(self.data["id"])
        return found or {"start": 0, "markers": {}, "tracks": []}

    def keep(self):
        """The same, to change it: looking changes nothing."""
        return self.project.setdefault("montages", {}).setdefault(self.data["id"], self.montage)

    def tracks(self, montage=None):
        """The video tracks, with the names Resolve gives to those nobody named."""
        tracks = list(self.montage["tracks"]) if montage is None else montage["tracks"]
        used = max([item["track_index"] for item in self.of_kind("video")], default=0)
        while len(tracks) < used:
            tracks.append({"name": f"Video {len(tracks) + 1}", "enabled": True})
        return tracks

    def GetTrackCount(self, kind):
        if kind == "video":
            return len(self.tracks())
        return max([item["track_index"] for item in self.of_kind(kind)], default=0)

    def GetTrackName(self, kind, index):
        return self.tracks()[index - 1]["name"] if kind == "video" else f"Audio {index}"

    def SetTrackName(self, _kind, index, name):
        self.tracks(self.keep())[index - 1]["name"] = name
        changed("SetTrackName")
        return True

    def GetIsTrackEnabled(self, kind, index):
        return self.tracks()[index - 1]["enabled"] if kind == "video" else True

    def SetTrackEnable(self, _kind, index, enabled):
        if WORLD["review_fault"] != "stays_on":
            self.tracks(self.keep())[index - 1]["enabled"] = enabled
        changed("SetTrackEnable")
        return True

    def AddTrack(self, _kind):
        if WORLD["review_fault"] == "no_track":
            return False
        tracks = self.tracks(self.keep())
        tracks.append({"name": f"Video {len(tracks) + 1}", "enabled": True})
        changed("AddTrack")
        return True

    def DeleteTrack(self, kind, index):
        del self.tracks(self.keep())[index - 1]
        self.data["items"] = [
            item
            for item in self.data["items"]
            if item["track"] != kind or item["track_index"] != index
        ]
        for item in self.of_kind(kind):
            item["track_index"] -= item["track_index"] > index
        changed("DeleteTrack")
        return True

    def DeleteClips(self, items, _ripple=False):
        gone = [id(item.data) for item in items]
        self.data["items"] = [item for item in self.data["items"] if id(item) not in gone]
        changed("Timeline.DeleteClips")
        return True

    def GetStartFrame(self):
        return self.montage["start"]

    def GetEndFrame(self):
        return max([item["end"] for item in self.data["items"]], default=self.montage["start"])

    def GetMarkers(self):
        return {float(place): dict(one) for place, one in self.montage["markers"].items()}

    def AddMarker(self, frame, *mark):
        color, name, note, duration, custom = (*mark, "")[:5]
        markers = self.keep()["markers"]
        if WORLD["review_fault"] == "no_marker" or str(frame) in markers:
            return False
        markers[str(frame)] = {
            "color": color,
            "name": name,
            "note": note,
            "duration": duration,
            "customData": custom,
        }
        changed("Timeline.AddMarker")
        return True

    def DeleteMarkerByCustomData(self, custom):
        markers = self.keep()["markers"]
        place = next((key for key, one in markers.items() if one["customData"] == custom), None)
        if place is None:
            return False
        del markers[place]
        changed("DeleteMarkerByCustomData")
        return True

    def GetItemListInTrack(self, kind, index):
        found = [item for item in self.of_kind(kind) if item["track_index"] == index]
        return [Item(item, self.project) for item in found]


class MediaPool(Remote):
    GetUniqueId = None

    def GetRootFolder(self):
        return Folder(self.project["root"], self.project)

    def ImportMedia(self, paths):
        if hidden():
            return None
        if FAULT == "no_patterns" and not all(isinstance(file, str) for file in paths):
            return []
        clips = add_media(self.project, paths)
        changed("ImportMedia")
        return clips

    def GetCurrentFolder(self):
        return Folder(current_bin(self.project), self.project)

    def SetCurrentFolder(self, folder):
        root = folder.data is self.project["root"]
        self.project["current_bin"] = "" if root else folder.data["name"]
        # Nobody measured it: the worst case.
        WORLD["selected"] = []
        changed("SetCurrentFolder")
        return True

    def GetSelectedClips(self):
        clips = (find_clip(self.project, one) for one in WORLD["selected"])
        return [Clip(clip, self.project) for clip in clips if clip is not None]

    def SetSelectedClip(self, clip):
        WORLD["selected"] = [clip.data["id"]]
        changed("SetSelectedClip")
        return True

    def AddSubFolder(self, folder, name):
        if WORLD["bins_locked"]:
            return None
        child = {"name": name, "clips": [], "bins": []}
        folder.data["bins"].append(child)
        # As Resolve does.
        self.project["current_bin"] = name
        changed("AddSubFolder")
        return Folder(child, self.project)

    def RefreshFolders(self):
        return True

    def DeleteFolders(self, folders):
        gone = [folder.data for folder in folders]
        for folder in bins(self.project["root"]):
            folder["bins"] = [child for child in folder["bins"] if child not in gone]
        changed("DeleteFolders")
        return True

    def DeleteClips(self, clips):
        self.delete({clip.data["id"] for clip in clips})
        changed("DeleteClips")
        return True

    def delete(self, identifiers):
        for folder in bins(self.project["root"]):
            folder["clips"] = [clip for clip in folder["clips"] if clip["id"] not in identifiers]

    def makes(self, function, name):
        """No timeline with some characters, and a dialog for a name that is taken."""
        if "/" in name or ":" in name:
            return False
        if any(one["name"] == name for one in self.project["timelines"]):
            open_dialog(function)
        return True

    def CreateEmptyTimeline(self, name):
        if not self.makes("CreateEmptyTimeline", name):
            return None
        timeline = {"id": str(uuid.uuid4()), "name": name, "items": []}
        self.project["timelines"].append(timeline)
        self.project["current_timeline"] = timeline["id"]
        clip = {"id": str(uuid.uuid4()), "name": name, "path": None, "timeline": timeline["id"]}
        current_bin(self.project)["clips"].append(clip)
        changed("CreateEmptyTimeline")
        return Timeline(timeline, self.project)

    def AppendToTimeline(self, clips):
        timeline = Project(self.project).GetCurrentTimeline()
        if isinstance(clips[0], dict):
            return self.place(timeline, clips[0])
        length = media_of(clips[0].data["path"])["frames"]
        item = {
            "track": "video",
            "track_index": 1,
            "start": TIMELINE_START,
            "end": TIMELINE_START + length,
            "source_start": 0,
            "source_end": length,
            "clip": clips[0].data["id"],
        }
        timeline.data["items"].append(item)
        changed("AppendToTimeline")
        return [Item(item, self.project)]

    def place(self, timeline, wanted):
        """One clip, on a track and at a frame."""
        fault = WORLD["review_fault"]
        start = wanted["recordFrame"] + (fault == "misplaced")
        if fault == "moves_a_clip":
            timeline.data["items"][0]["end"] += 1
        item = {
            "track": "video",
            "track_index": wanted["trackIndex"],
            "start": start,
            "end": start + wanted["endFrame"] - wanted["startFrame"] + 1,
            "source_start": 0,
            "source_end": wanted["endFrame"],
            "clip": wanted["mediaPoolItem"].data["id"],
        }
        timeline.data["items"].append(item)
        changed("AppendToTimeline")
        return [Item(item, self.project)]

    def DeleteTimelines(self, timelines):
        gone = {timeline.data["id"] for timeline in timelines}
        project = self.project
        project["timelines"] = [one for one in project["timelines"] if one["id"] not in gone]
        if project["current_timeline"] in gone:
            project["current_timeline"] = None
        self.delete(
            {
                clip["id"]
                for folder in bins(project["root"])
                for clip in folder["clips"]
                if clip.get("timeline") in gone
            }
        )
        changed("DeleteTimelines")
        return True

    def CreateTimelineFromClips(self, name, clips):
        if not self.makes("CreateTimelineFromClips", name):
            return None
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
        current_bin(self.project)["clips"].append(clip)
        changed("CreateTimelineFromClips")
        return Timeline(timeline, self.project)


class Project(Remote):
    def __init__(self, data, project=None):
        super().__init__(data, project)
        self.render = data.setdefault("render", {"settings": {}, "jobs": []})
        if WORLD.get("no_render_list"):
            self.GetRenderJobList = None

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
        return {
            "Apple ProRes 422 Proxy": "ProRes422P",
            "Apple ProRes 422": "ProRes422",
            "DNxHR HQX 10-bit": "DNxHRHQX10",
            "DNxHR LB": "DNxHRLB",
        }

    def set_render(self, name, **values):
        self.render["settings"].update(values)
        changed(name)
        return True

    def SetCurrentRenderFormatAndCodec(self, name, codec):
        return self.set_render("SetCurrentRenderFormatAndCodec", format=name, codec=codec)

    def GetCurrentRenderFormatAndCodec(self):
        settings = self.render["settings"]
        return {"format": settings.get("format", ""), "codec": settings.get("codec", "")}

    def GetCurrentRenderMode(self):
        return self.render["settings"].get("mode", 1)

    def SetCurrentRenderMode(self, mode):
        return self.set_render("SetCurrentRenderMode", mode=mode)

    def SetRenderSettings(self, settings):
        if "TargetDir" in WORLD["fixed_settings"]:
            return False
        settings = dict(settings)
        if "TargetDir" in settings:
            self.data["settings"]["TargetDir"] = settings.pop("TargetDir")
        return self.set_render("SetRenderSettings", **settings)

    def GetRenderPresetList(self):
        return list(WORLD["presets"])

    def SaveAsNewRenderPreset(self, name):
        if name in WORLD["presets"]:
            return False
        # Without the target folder, which Resolve may not keep.
        WORLD["presets"][name] = dict(self.render["settings"])
        changed("SaveAsNewRenderPreset")
        return True

    def LoadRenderPreset(self, name):
        if WORLD["render_fault"] == "settings_lost" or name not in WORLD["presets"]:
            return False
        self.render["settings"] = dict(WORLD["presets"][name])
        changed("LoadRenderPreset")
        return True

    def DeleteRenderPreset(self, name):
        found = WORLD["presets"].pop(name, None) is not None
        changed("DeleteRenderPreset")
        return found

    def GetRenderJobList(self):
        return [
            {
                "JobId": job["id"],
                "RenderJobName": job["name"],
                "TimelineName": job["timeline"],
                **job["settings"],
            }
            for job in self.render["jobs"]
        ]

    def job(self, identifier):
        return next(job for job in self.render["jobs"] if job["id"] == identifier)

    def AddRenderJob(self):
        timeline = self.GetCurrentTimeline()
        target = self.data["settings"].get("TargetDir")
        if timeline is None or not target or hidden():
            return ""
        if WORLD["jobs_refused"]:
            # As a real one does now and then, for no reason that shows.
            WORLD["jobs_refused"] -= 1
            write_world()
            return ""
        job = {
            "id": str(uuid.uuid4()),
            "name": f"Job {len(self.render['jobs']) + 1}",
            "timeline": timeline.GetName(),
            "settings": {
                **self.render["settings"],
                "TargetDir": target,
                "OutputFilename": "render_0001.mov",
            },
            "percent": 0,
            "failed": False,
        }
        self.render["jobs"].append(job)
        changed("AddRenderJob")
        return "" if FAULT == "job_added_in_silence" else job["id"]

    def DeleteRenderJob(self, identifier):
        self.render["jobs"].remove(self.job(identifier))
        changed("DeleteRenderJob")
        return True

    def StartRendering(self, jobs):
        if rendering():
            changed("StartRendering during a render")
        if WORLD["render_fault"] == "refused":
            return False
        WORLD["rendering"] = jobs[0]
        WORLD["page"] = "deliver"
        changed("StartRendering")
        return True

    def StopRendering(self):
        """Gives nothing back, and the render is not over when it returns."""
        if rendering():
            WORLD["stopping"] = LOOKS_TO_STOP
        changed("StopRendering")

    def IsRenderingInProgress(self):
        if WORLD["stopping"]:
            WORLD["stopping"] -= 1
            if not WORLD["stopping"]:
                WORLD["rendering"] = None
            write_world()
        return rendering()

    def advance(self, job):
        """Half of the job each time someone looks at it."""
        fault = WORLD["render_fault"]
        if fault == "stuck" or WORLD["stopping"]:
            return
        if fault == "fails":
            job["failed"] = True
            WORLD["rendering"] = None
            return
        job["percent"] += 50
        if job["percent"] == COMPLETE:
            self.write(job, fault)
        elif fault == "stopped":
            WORLD["rendering"] = None

    def write(self, job, fault):
        WORLD["rendering"] = None
        timelines = self.data["timelines"]
        timeline = next(one for one in timelines if one["name"] == job["timeline"])
        source = find_clip(self.data, timeline["items"][0]["clip"])["path"]
        # Resolve chooses the name: Banc must not rely on it.
        target = os.path.join(job["settings"]["TargetDir"], "render_0001.mov")
        with open(source, "rb") as file:
            content = file.read()
        if not content.startswith(b"{"):
            shutil.copyfile(source, target)
            return
        media = media_of(source)
        media["width"], media["height"] = (
            job["settings"].get(name, 1080) for name in ("FormatWidth", "FormatHeight")
        )
        if fault == "shorter":
            media["frames"] -= 1
        with open(target, "w", encoding="utf-8") as file:
            json.dump(media, file)

    def GetRenderJobStatus(self, identifier):
        if FAULT == "status_lost":
            raise RuntimeError("the connection was lost")
        job = self.job(identifier)
        if WORLD["rendering"] == identifier:
            self.advance(job)
            changed("Rendered")
        if job.get("silent"):
            return None
        # The status is translated by Resolve: French here, on purpose.
        if WORLD["rendering"] == identifier:
            text = "Exportation"
        elif job["percent"] == COMPLETE:
            text = "Terminer"
        else:
            text = "Annulé" if job["percent"] else "Prêt"
        status = {"JobStatus": text, "CompletionPercentage": job["percent"]}
        if job["failed"]:
            status.update(JobStatus="Échec", Error="Disque plein")
        if job.get("took_ms") is not None:
            status["TimeTakenToRenderInMs"] = job["took_ms"]
        return status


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
        if FAULT == "render_starts" and self.reads == 1:
            WORLD["rendering"] = "theirs"
        if FAULT == "render_ends" and self.reads > 1:
            WORLD["rendering"] = None
        for project in WORLD["projects"]:
            if project["id"] == WORLD["current_project"]:
                return Project(project)
        return None

    def SaveProject(self):
        if hidden():
            return None
        project = self.GetCurrentProject()
        if project is not None and not project.data["saved"]:
            # It asks for a name.
            WORLD["dialog"] = True
            write_world()
            return None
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
            "in_use": False,
            "settings": {},
            "root": {"name": "Master", "clips": [], "bins": []},
            "timelines": [],
            "current_timeline": None,
        }
        WORLD["projects"].append(project)
        if FAULT == "created_by_another":
            changed("CreatedByAnother")
            return None
        WORLD.update(current_project=project["id"], selected=[])
        changed("CreateProject")
        return Project(project)

    def CloseProject(self, project):
        if WORLD["current_project"] != project.data["id"]:
            return False
        WORLD.update(current_project=None, selected=[])
        changed("CloseProject")
        return True

    def LoadProject(self, name):
        project = self.by_name(name)
        if project is None or project["locked"]:
            return None
        if project["in_use"]:
            # It offers to open it for reading only.
            open_dialog("LoadProject")
        WORLD.update(current_project=project["id"], selected=[])
        WORLD["opened"].append(project["id"])
        changed("LoadProject")
        return Project(project)

    def DeleteProject(self, name):
        project = self.by_name(name)
        if project is None or project["id"] == WORLD["current_project"] or WORLD.get("no_delete"):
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
        if hidden():
            return None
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
        if hidden() or FAULT == "silent_library":
            return None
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

    def GetMediaStorage(self):
        return MediaStorage({})

    def GetCurrentPage(self):
        return None if hidden() else WORLD["page"]

    def Quit(self):
        WORLD["fault"] = "closed"
        WORLD["current_project"] = None
        changed("Quit")

    def OpenPage(self, page):
        WORLD["page"] = page
        changed("OpenPage")
        return True


def shorten_waits():
    """What this one hides, it hides at once and for good."""
    for module, name, seconds in (
        ("bridge", "HIDDEN_SECONDS", 0.2),
        ("bridge", "HIDDEN_PAUSE", 0.05),
        ("bridge_check", "TIME_TO_ANSWER", 1),
        ("rushes", "SETTLE_SECONDS", 0),
    ):
        if module in sys.modules:
            setattr(sys.modules[module], name, seconds)


def scriptapp(_name):
    shorten_waits()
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

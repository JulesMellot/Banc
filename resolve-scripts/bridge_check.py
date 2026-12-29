"""Tries on a real Resolve the behaviors Banc relies on (section 12 of docs/PLAN.md).

Run by `banc-session bridge-check`. Saves the open project, works in a
temporary one, deletes it and opens the first one again. The report holds no
path and no name of the user's.

To add a check: write a function that takes the Workbench and returns
(status, facts), and add it to CHECKS.
"""

import math
import os
import platform
import re
import shutil
import struct
import tempfile
import time
import uuid
import wave
import zipfile
import zlib

import bridge
import links
import media
import notes
import renders
import review
import rushes

PREFIX = "Banc bridge-check "

WORKS = "works"
DIFFERS = "differs"
FAILED = "failed"
NOT_TRIED = "not_tried"

# After this time, the remaining checks are skipped, to leave time to clean up.
# banc_resolve::script stops the whole script after 8 minutes.
TIME_FOR_CHECKS = 300
TIME_FOR_RENDER = 60
# For a render that a check left behind to end by itself, before it is stopped.
TIME_TO_END = 5
# For Resolve to say again which library is open, as after a render.
TIME_TO_ANSWER = 20
# For Resolve to let go of a project.
TIME_TO_LET_GO = 5
FILES_BESIDE = 40
IMAGES_OF_A_SEQUENCE = 5
COMPLETE = 100
RATE = 48000
# What `banc_resolve::metadata` may write, with values in its form.
METADATA = {
    "Camera Manufacturer": "Banc",
    "Camera Type": "Test",
    "Scene": "12",
    "Take": "3",
    "Camera FPS": "50",
    "ISO": "800",
    "White Point (Kelvin)": "5600",
    "White Balance Tint": "2",
    "Shutter": "1/50",
    "Camera Aperture": "f2.8",
    "Focal Point (mm)": "35",
    "Lens Type": "Test 35mm",
    "ND Filter": "2 stops",
    "Gamma Notes": "Test Log",
    "Color Space Notes": "Test Gamut",
    "LUT Used": "Test",
}

NOT_TRIED_HERE = (
    ("locked_bin", "needs a second workstation in a collaborative project"),
    ("start_resolve", "Resolve is already open"),
    ("start_resolve_for_render", "Resolve is already open"),
    ("create_at_the_same_time", "needs a second workstation in a shared library"),
    ("collaboration_latency", "needs a shared library: the window shows the latency"),
    ("silent_package_installation", "does not involve Resolve"),
)


class Trace:
    """The last changes, to tell after which one Resolve hides its library.

    Outside a render, that is a dialog that waits: some calls never return
    then, and others refuse for no reason. Holds the names of functions of
    Resolve and times, nothing of the person's.
    """

    KEPT = 12
    CHANGING = re.compile(
        "(Set|Add|Create|Delete|Append|Import|Load|Save|Start|Stop|Replace|Link|Export|Close|Open)"
    )

    def __init__(self):
        self.ask = bridge.call
        self.manager = None
        self.check = None
        self.last = []
        self.losses = []
        self.since = None

    def watch(self, manager):
        """From now on, looks at the library after each change, and while a render is followed."""
        self.manager = manager
        bridge.call = self.call

    def call(self, target, name, *args):
        if self.since is not None and self.CHANGING.match(name):
            self.look()
            if self.since is not None:
                raise bridge.BridgeError(bridge.DIALOG, f"{name}: the library is hidden")
        started = time.monotonic()
        try:
            return self.ask(target, name, *args)
        finally:
            is_change = self.CHANGING.match(name) is not None
            if is_change:
                self.last.append((name, started, time.monotonic() - started))
                del self.last[: -self.KEPT]
            if is_change or name == "IsRenderingInProgress" or self.since is not None:
                self.look()

    def look(self):
        try:
            hidden = self.ask(self.manager, "GetCurrentDatabase") is None
            project = self.ask(self.manager, "GetCurrentProject") if hidden else None
            if project is not None and self.ask(project, "IsRenderingInProgress"):
                return
            # Once more: a render may have ended between the two questions.
            hidden = hidden and self.ask(self.manager, "GetCurrentDatabase") is None
        except Exception:
            return
        now = time.monotonic()
        if hidden and self.since is None:
            self.since = now
            calls = [
                f"{name} {took:.2f} s, {now - started:.2f} s before"
                for name, started, took in self.last
            ]
            self.losses.append({"check": self.check, "last_calls": calls})
        elif not hidden and self.since is not None:
            self.losses[-1]["seconds"] = round(now - self.since, 2)
            self.since = None


def write_tone(path, seconds, pitch):
    with wave.open(path, "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes(
            b"".join(
                struct.pack("<h", int(8000 * math.sin(2 * math.pi * pitch * n / RATE)))
                for n in range(RATE * seconds)
            )
        )


def write_image(path, width=1920, height=1080):
    """A plain grey PNG."""

    def chunk(kind, data):
        checksum = zlib.crc32(kind + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", checksum)

    rows = (b"\x00" + b"\x80\x80\x80" * width) * height
    with open(path, "wb") as file:
        file.write(b"\x89PNG\r\n\x1a\n")
        file.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)))
        file.write(chunk(b"IDAT", zlib.compress(rows)))
        file.write(chunk(b"IEND", b""))


def same_file(first, second):
    try:
        return bool(first) and os.path.samefile(first, second)
    except OSError:
        return False


def verdict(facts, *needed):
    """`works` if every needed fact is true."""
    return (WORKS if all(facts[name] for name in needed) else DIFFERS), facts


# Where an item sits in a timeline.
PLACES = ("track", "track_index", "start", "end", "source_start", "source_end")


class Workbench:
    """The temporary project and the files the checks share."""

    def __init__(self, resolve, manager, project, folder):
        self.resolve = resolve
        self.manager = manager
        self.project = project
        self.pool = bridge.need(project, "GetMediaPool")
        self.folder = folder
        self.tone = None
        self.rendered = None

    def path(self, *names):
        path = os.path.join(self.folder, *names)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        return path

    def import_file(self, path):
        clips = bridge.call(self.pool, "ImportMedia", [path])
        if not clips:
            raise bridge.BridgeError(bridge.REFUSED, "ImportMedia returned nothing")
        return clips[0]

    def timeline(self, name, clip):
        timeline = bridge.need(self.pool, "CreateTimelineFromClips", name, [clip])
        bridge.call(self.project, "SetCurrentTimeline", timeline)
        return timeline

    def observe(self, **request):
        """Observes the temporary project, whatever the database, and no other project."""
        current = bridge.need(self.manager, "GetCurrentProject")
        if bridge.need(current, "GetUniqueId") != bridge.need(self.project, "GetUniqueId"):
            raise bridge.BridgeError(bridge.REFUSED, "the temporary project is no longer open")
        request["local_projects"] = True
        return bridge.observe(self.resolve, request)

    def positions(self):
        """Where each item of the current timeline sits, whatever its media."""
        items = self.observe(timeline=True)["timeline"]["items"]
        return [[item[name] for name in PLACES] for item in items]

    def add_job(self, facts):
        """Adds a job for the current timeline as Banc does. Gives its identifier."""
        name = bridge.need(bridge.need(self.project, "GetCurrentTimeline"), "GetName")
        # Resolve now and then gives nothing the first time.
        job, facts["tries_to_add_the_job"] = rushes.add_job_counted(BenchSession(self), name)
        facts["job_added"] = job is not None
        return None if job is None else job["JobId"]


def check_project_id(bench):
    before = bridge.need(bench.project, "GetUniqueId")
    saved = bool(bridge.call(bench.manager, "SaveProject"))
    current = bridge.need(bench.manager, "GetCurrentProject")
    facts = {"saved": saved, "id_kept": bridge.need(current, "GetUniqueId") == before}
    return verdict(facts, "saved", "id_kept")


SCREENS = (
    "Rec.709 Gamma 2.2",
    "sRGB",
    "P3-D65",
    "Rec.2100 ST2084",
    "Rec.2100 HLG",
    "Rec.709 Gamma 2.4",
)
CAMERAS = (
    "ARRI LogC3",
    "ARRI LogC4",
    "S-Gamut3/S-Log3",
    "S-Gamut3.Cine/S-Log3",
    "Canon Cinema Gamut/Canon Log 2",
    "Canon Cinema Gamut/Canon Log 3",
    "Panasonic V-Gamut/V-Log",
    "DJI D-Gamut/D-Log",
    "Rec.709 Gamma 2.4",
)


def check_project_settings(bench):
    """What Banc gives a new project, while it holds nothing."""
    cache = os.path.dirname(bench.path("cache", "file"))
    settings = (
        ("colorScienceMode", "davinciYRGBColorManagedv2"),
        ("colorScienceMode", "acescct"),
        ("colorScienceMode", "davinciYRGB"),
        ("timelineFrameRate", "23.976"),
        ("timelineFrameRate", "119.88"),
        ("timelineFrameRate", "25"),
        ("timelineInputResMismatchBehavior", "scaleToCrop"),
        ("timelineResolutionWidth", "3840"),
        ("timelineResolutionHeight", "2160"),
        ("perfCacheClipsLocation", cache),
        ("colorGalleryStillsLocation", cache),
        (bridge.RENDER_FOLDER, cache),
    )
    facts = {"blank": bridge.is_blank(bench.project)}
    for key, value in settings:
        name = key if value == cache else f"{key}={value}"
        facts[name] = bridge.apply_setting(bench.project, key, value) != "refused"
    needed = list(facts)
    # Recorded: Resolve refuses `videoCaptureLocation`. Perhaps another name.
    listed = bridge.call(bench.project, "GetSetting", "")
    names = listed if isinstance(listed, dict) else {}
    facts["capture_names"] = sorted(name for name in names if "capture" in name.lower())
    return verdict(facts, *needed)


def check_color_settings(bench):
    """Every space that a template can give. The names of the cameras are not confirmed."""
    settings = [
        ("colorScienceMode", "davinciYRGB"),
        ("separateColorSpaceAndGamma", "0"),
        ("colorSpaceTimeline", "Rec.709 Gamma 2.4"),
        ("colorSpaceOutput", "Rec.709-A"),
        ("colorScienceMode", "davinciYRGBColorManagedv2"),
        ("isAutoColorManage", "0"),
        ("rcmPresetMode", "Custom"),
        ("separateColorSpaceAndGamma", "0"),
        ("colorSpaceTimeline", "DaVinci WG/Intermediate"),
    ]
    settings += [("colorSpaceOutput", name) for name in SCREENS]
    settings += [("colorSpaceInput", name) for name in CAMERAS]
    tones = ("None", "Simple", "Luminance Mapping", "Saturation Preserving", "DaVinci")
    settings += [("colorSpaceOutputToneMapping", name) for name in tones]
    settings += [("colorScienceMode", "acescc"), ("colorScienceMode", "acescct")]
    outputs = ("Rec.709 BT.1886", "P3-D65", "Rec.2100 ST2084 (1000 nit)")
    settings += [("colorAcesODT", name) for name in outputs]
    settings.append(("colorScienceMode", "davinciYRGB"))
    facts = {}
    for key, value in settings:
        accepted = bridge.apply_setting(bench.project, key, value) != "refused"
        facts[f"{key}={value}"] = accepted
    return verdict(facts, *facts)


def check_foreign_folder(bench):
    """A folder of another system stays as written: a Mac and a PC share one setting."""
    key = "colorGalleryStillsLocation"
    ours = os.path.dirname(bench.path("cache", "file"))
    windows = bridge.system_of(ours) == "windows"
    theirs = "/Users/Shared/Banc/check" if windows else "C:\\Users\\Public\\Banc\\check"
    project = bench.project
    facts = {
        "accepted": bool(bridge.call(project, "SetSetting", key, theirs)),
        "read_back": bridge.same_setting(bridge.call(project, "GetSetting", key), theirs),
        "kept": bridge.apply_setting(project, key, ours, True) == "kept",
        "replaced": bridge.apply_setting(project, key, ours) == "applied",
    }
    return verdict(facts, *facts)


def check_collaboration_setting(bench):
    """Recorded only: the documentation has no way to turn collaboration on."""
    settings = bridge.call(bench.project, "GetSetting", "")
    names = settings if isinstance(settings, dict) else {}
    found = sorted(name for name in names if "collab" in name.lower())
    return WORKS, {"settings_listed": len(names), "names": found}


def check_new_clips(bench):
    everything = {"project": None, "known": [], "limit": 1000}
    path = bench.path("media", "tone.wav")
    write_tone(path, 2, 440)
    empty = bench.observe(clips=everything)
    bench.tone = bench.import_file(path)
    first = bench.observe(clips=everything)
    known = [clip["id"] for clip in first["clips"]]
    again = bench.observe(clips={"project": first["project"]["id"], "known": known, "limit": 1000})
    facts = {
        "empty_at_first": empty["clips"] == [],
        "found": len(first["clips"]) == 1,
        "path_matches": any(same_file(clip["path"], path) for clip in first["clips"]),
        "not_found_twice": again["clips"] == [],
    }
    return verdict(facts, "found", "path_matches", "not_found_twice")


def check_timeline_items(bench):
    bench.timeline("tone", bench.tone)
    items = bench.observe(timeline=True)["timeline"]["items"]
    identifier = bridge.need(bench.tone, "GetMediaId")
    facts = {
        "items": len(items),
        "clip_found": any(item["clip"] == identifier for item in items),
        "path_found": any(
            same_file(item["path"], bench.path("media", "tone.wav")) for item in items
        ),
        "source_range": all(item["source_start"] is not None for item in items),
    }
    return verdict(facts, "clip_found", "path_found")


def check_replace_clip(bench):
    original = bench.path("media", "tone.wav")
    copy = bench.path("copy", "tone.wav")
    shutil.copyfile(original, copy)
    identifier = bridge.need(bench.tone, "GetMediaId")
    before = bench.positions()
    accepted = bool(bridge.call(bench.tone, "ReplaceClip", copy))
    facts = {
        "timeline_not_empty": bool(before),
        "accepted": accepted,
        "path_changed": same_file(bridge.clip_path(bench.tone), copy),
        "timeline_unchanged": bench.positions() == before,
        "clip_id_kept": bridge.need(bench.tone, "GetMediaId") == identifier,
        "back_accepted": bool(bridge.call(bench.tone, "ReplaceClip", original)),
    }
    facts["back_to_original"] = same_file(bridge.clip_path(bench.tone), original)
    facts["timeline_unchanged_after_back"] = bench.positions() == before
    return verdict(facts, *facts)


def check_replace_command(bench):
    """The command Banc runs, on a clip that a person gave a color to, in two timelines."""
    original = bench.path("media", "tone.wav")
    copy = bench.path("command", "tone 2.wav")
    shutil.copyfile(original, copy)
    first = bridge.call(bench.project, "GetCurrentTimeline")
    bench.timeline("replace", bench.tone)
    if first is not None:
        bridge.call(bench.project, "SetCurrentTimeline", first)
    colored = bool(bridge.call(bench.tone, "SetClipColor", "Orange"))
    marked = bool(bridge.call(bench.tone, "AddMarker", 1, "Blue", "Banc", "", 1))
    identifier = bridge.need(bench.tone, "GetMediaId")
    uses = bridge.uses_of(bench.project, {identifier})
    own_path = bridge.clip_path(bench.tone)

    def replace(source, target):
        order = {"id": identifier, "from": source, "to": target}
        return bridge.replace_clip(bench.project, bench.tone, order, lambda: True)

    facts = {
        "color_given": colored,
        "marker_given": marked,
        "used_in_two_timelines": len({use[0] for use in uses}) > 1,
        "outcome": replace(own_path, copy),
        "color_kept": bridge.call(bench.tone, "GetClipColor") == "Orange",
    }
    facts["replaced"] = facts["outcome"] == "replaced"
    # Whatever happened, the next checks need the clip on its own file.
    now = bridge.clip_path(bench.tone)
    facts["back"] = bridge.same_path(now, original) or replace(now, original) == "replaced"
    return verdict(facts, "used_in_two_timelines", "replaced", "color_kept", "back")


def check_replace_open_file(bench):
    """Replaces on the disk a file the open project uses, then has Resolve read it again.

    What moves in the timeline is only recorded: Banc never gives a clip the
    path it has already.
    """
    path = bench.path("media", "tone.wav")
    newer = bench.path("media", "newer.wav")
    write_tone(newer, 3, 880)
    try:
        os.replace(newer, path)
    except OSError as error:
        return DIFFERS, {"file_replaced": False, "error": bridge.describe_error(error)}
    duration = bridge.call(bench.tone, "GetClipProperty", "Duration")
    before = bench.positions()
    facts = {
        "file_replaced": True,
        "reload_accepted": bool(bridge.call(bench.tone, "ReplaceClip", path)),
    }
    after = bench.positions()
    facts["timeline_unchanged"] = after == before
    facts["items_kept"] = len(after) == len(before)
    facts["moved"] = [
        name
        for number, name in enumerate(PLACES)
        if any(old[number] != new[number] for old, new in zip(before, after))
    ]
    # The new file is one second longer.
    facts["new_content_seen"] = bridge.call(bench.tone, "GetClipProperty", "Duration") != duration
    return verdict(facts, "file_replaced", "reload_accepted", "new_content_seen")


def check_timeline_sources(bench):
    """Finds the files of a timeline nested in another, then of a compound clip.

    `compound_opened` false is what Banc expects: it then gives the name of the
    compound clip instead of its files.
    """
    tone = bench.path("media", "tone.wav")

    def look():
        return bridge.timeline_sources(bench.project, timeline)

    def finds_tone(found):
        return any(same_file(path, tone) for path in found["paths"])

    timeline = bench.timeline("sources", bench.tone)
    facts = {"file_found": finds_tone(look())}
    inside = next(
        (
            clip
            for clip in bridge.pool_clips(bench.project)
            if bridge.clip_path(clip) is None and bridge.need(clip, "GetName") == "sources"
        ),
        None,
    )
    facts["timeline_in_pool"] = inside is not None
    if inside is None:
        return DIFFERS, facts
    timeline = bench.timeline("nested", inside)
    facts["nested_opened"] = finds_tone(look())
    timeline = bench.timeline("compound", bench.tone)
    items = [
        item
        for kind in ("video", "audio")
        for item in bridge.call(timeline, "GetItemListInTrack", kind, 1) or []
    ]
    made = bridge.call(timeline, "CreateCompoundClip", items, {"name": "inside"})
    facts["compound_made"] = bool(made)
    found = look()
    facts["compound_opened"] = finds_tone(found)
    facts["compound_told"] = facts["compound_opened"] or bool(found["unopened"])
    return verdict(facts, "file_found", "nested_opened", "compound_told")


def find_proxy_codec(project):
    for description, name in (bridge.call(project, "GetRenderCodecs", "mov") or {}).items():
        if "DNXHRLB" in (description + "|" + name).upper().replace(" ", ""):
            return name
    return None


def check_proxy_format(bench):
    codec = find_proxy_codec(bench.project)
    if codec is None:
        return DIFFERS, {"codec_found": False}
    accepted = bridge.call(bench.project, "SetCurrentRenderFormatAndCodec", "mov", codec)
    current = bridge.call(bench.project, "GetCurrentRenderFormatAndCodec") or {}
    facts = {
        "codec_found": True,
        "accepted": bool(accepted),
        "read_back": current.get("codec") == codec,
    }
    return verdict(facts, *facts)


def wait_for_render(bench, job, facts):
    """Follows a job to its end, then waits until Resolve says which library is
    open. Before that, it saves nothing: nothing may be changed. False if it
    does not come back."""
    deadline = time.monotonic() + TIME_FOR_RENDER
    while True:
        status = bridge.call(bench.project, "GetRenderJobStatus", job) or {}
        running = bridge.call(bench.project, "IsRenderingInProgress")
        if not running or time.monotonic() > deadline:
            break
        time.sleep(0.5)
    ended = time.monotonic()
    facts["finished_in_time"] = not running
    facts["percentage_complete"] = status.get("CompletionPercentage") == COMPLETE
    # Recorded to compare languages. Banc never reads the status.
    facts["status_text"] = str(status.get("JobStatus"))
    facts["status_fields"] = sorted(status)
    facts["answers_after"] = not running and bool(answers_again(bench.manager))
    facts["seconds_to_answer"] = round(time.monotonic() - ended, 2)
    return facts["answers_after"]


def check_render(bench):
    """Renders a still in individual clips, as proxies will be, and follows the job."""
    image = bench.path("media", "still.png")
    write_image(image)
    bench.timeline("still", bench.import_file(image))
    output = os.path.dirname(bench.path("render", "file"))
    project = bench.project
    settings = {"TargetDir": output, "CustomName": "render", "SelectAllFrames": True}
    facts = {
        "individual_clips": bool(bridge.call(project, "SetCurrentRenderMode", 0)),
        "settings_accepted": bool(bridge.call(project, "SetRenderSettings", settings)),
    }
    job = bench.add_job(facts)
    if not job:
        return DIFFERS, facts
    facts["started"] = bool(bridge.call(project, "StartRendering", [job]))
    wait_for_render(bench, job, facts)
    files = [os.path.join(root, name) for root, _, names in os.walk(output) for name in names]
    sizes = [os.path.getsize(path) for path in files]
    time.sleep(1)
    facts["files"] = len(files)
    facts["size_stable"] = bool(files) and sizes == [os.path.getsize(path) for path in files]
    if files:
        bench.rendered = files[0]
    needed = ("started", "finished_in_time", "answers_after", "percentage_complete")
    return verdict(facts, *needed, "size_stable")


def check_render_queue(bench):
    """What the queue says of a render in a single file, during it and after."""
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the timeline and the format of the render"}
    project = bench.project
    output = os.path.dirname(bench.path("queue", "file"))
    settings = {"TargetDir": output, "CustomName": "queue", "SelectAllFrames": True}
    timeline = bridge.need(bridge.need(project, "GetCurrentTimeline"), "GetName")
    facts = {
        "single_clip": bool(bridge.call(project, "SetCurrentRenderMode", 1)),
        "settings_accepted": bool(bridge.call(project, "SetRenderSettings", settings)),
    }
    job = bench.add_job(facts)
    if not job:
        return DIFFERS, facts

    def look():
        started = time.monotonic()
        queue = bench.observe(renders={"finished": [], "limit": 200})["renders"]
        found = None
        if queue is not None:
            found = next((one for one in queue["jobs"] if one["id"] == str(job)), None)
        return queue, found, round(time.monotonic() - started, 2)

    facts["started"] = bool(bridge.call(project, "StartRendering", [job]))
    queue, _, facts["seconds_during"] = look()
    facts["answers_during"] = queue is not None
    # Recorded only: so small a render may already be over.
    facts["seen_rendering"] = bool(queue and queue["rendering"])
    wait_for_render(bench, job, facts)
    queue, found, facts["seconds_after"] = look()
    listed = (bridge.render_jobs(project) or [{}])[-1]
    facts["fields"] = sorted(str(field) for field in listed)
    # Recorded to compare languages. Banc never reads it.
    facts["mode_text"] = str(listed.get("RenderMode"))
    facts["listed"] = found is not None
    facts["idle_after"] = queue is not None and not queue["rendering"]
    found = found or {"timeline": None, "percent": None, "path": None, "took_ms": None}
    facts["timeline_named"] = found["timeline"] == timeline
    facts["percentage_complete"] = found["percent"] == COMPLETE
    facts["file_named"] = bool(found["path"]) and os.path.isfile(found["path"])
    facts["duration_given"] = found["took_ms"] is not None
    return verdict(
        facts,
        "started",
        "answers_during",
        "finished_in_time",
        "answers_after",
        "listed",
        "idle_after",
        "timeline_named",
        "percentage_complete",
        "file_named",
    )


def kind_of(function, *args):
    """What a call gives, without its value, which may be a name or a path."""
    try:
        value = function(*args)
    except Exception:
        return "error", None
    if value is None:
        return "nothing", None
    if isinstance(value, bool):
        return ("true" if value else "false"), value
    if isinstance(value, (str, list, tuple, dict)) and not value:
        return "empty", value
    return "value", value


def calls_to_try(bench, job, added):
    """What Banc calls, and Resolve may refuse during a render.

    Nothing that opens, closes or deletes a project, nor starts another
    render: nobody knows whether a dialog would then wait for a person.
    """
    project, manager = bench.project, bench.manager

    def add_job():
        identifier = bridge.call(project, "AddRenderJob")
        if identifier:
            added.append(identifier)
        return identifier

    def on(target, name, *args):
        return name, lambda: bridge.call(target, name, *args)

    return (
        on(bench.resolve, "GetProductName"),
        on(bench.resolve, "GetVersionString"),
        on(bench.resolve, "GetProjectManager"),
        on(bench.resolve, "GetCurrentPage"),
        on(bench.resolve, "GetMediaStorage"),
        on(manager, "GetCurrentDatabase"),
        on(manager, "GetDatabaseList"),
        on(manager, "GetCurrentProject"),
        on(manager, "GetProjectListInCurrentFolder"),
        on(manager, "SaveProject"),
        on(project, "GetName"),
        on(project, "GetUniqueId"),
        on(project, "GetSetting", "timelineFrameRate"),
        on(project, "GetTimelineCount"),
        on(project, "GetCurrentTimeline"),
        on(project, "GetMediaPool"),
        on(bench.pool, "GetRootFolder"),
        on(bench.pool, "GetCurrentFolder"),
        on(bench.pool, "ImportMedia", [bench.path("media", "tone.wav")]),
        on(project, "GetRenderPresetList"),
        on(project, "GetRenderJobList"),
        on(project, "GetRenderJobStatus", job),
        ("AddRenderJob", add_job),
    )


def check_during_render(bench):
    """The table of docs/resolve-behavior.md: each call before, during and after a render."""
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the timeline and the format of the render"}
    project = bench.project
    image = bench.import_file(bench.path("media", "still.png"))
    # Long enough for all the calls: the render is stopped after them.
    timeline = bridge.need(bench.pool, "CreateTimelineFromClips", "long", [image] * 20)
    bridge.call(project, "SetCurrentTimeline", timeline)
    # The project was opened again since the other renders.
    codec = find_proxy_codec(project)
    if codec is not None:
        bridge.call(project, "SetCurrentRenderFormatAndCodec", "mov", codec)
    bridge.call(project, "SetCurrentRenderMode", 1)
    output = os.path.dirname(bench.path("during", "file"))
    settings = {"TargetDir": output, "CustomName": "during", "SelectAllFrames": True}
    facts = {"settings_accepted": bool(bridge.call(project, "SetRenderSettings", settings))}
    job = bench.add_job(facts)
    if not job:
        return DIFFERS, facts
    added = []
    calls = calls_to_try(bench, job, added)

    def try_all():
        return [kind_of(function)[0] for _, function in calls]

    before = try_all()
    identifier = bridge.need(project, "GetUniqueId")
    facts["started"] = bool(bridge.call(project, "StartRendering", [job]))
    rendering = bridge.is_rendering(project)
    during = try_all()
    current = bridge.call(bench.manager, "GetCurrentProject")
    # What Banc knows its project by meanwhile.
    facts["project_known"] = (
        current is not None and bridge.call(current, "GetUniqueId") == identifier
    )
    # False: it was over before the end of the calls, which prove nothing.
    facts["rendering_all_along"] = rendering and bridge.is_rendering(project)
    started = time.monotonic()
    facts["stopped"] = bridge.stop_rendering(project)
    facts["seconds_to_stop"] = round(time.monotonic() - started, 2)
    facts["answers_after"] = answers_again(bench.manager)
    facts["seconds_to_answer"] = round(time.monotonic() - started, 2)
    after = try_all()
    for identifier in [*added, job]:
        bridge.call(project, "DeleteRenderJob", identifier)
    facts["calls"] = {
        name: " > ".join(kinds) for (name, _), *kinds in zip(calls, before, during, after)
    }
    facts["same_after"] = before == after
    needed = ("started", "rendering_all_along", "project_known", "stopped", "answers_after")
    return verdict(facts, *needed, "same_after")


def check_proxy_link(bench):
    """A proxy in `Proxy/` is linked by the import, and any other by LinkProxyMedia."""
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the rendered file"}
    suffix = os.path.splitext(bench.rendered)[1]
    original = bench.path("rushes", "A001" + suffix)
    beside = bench.path("rushes", "Proxy", "A001" + suffix)
    alone = bench.path("rushes", "A002" + suffix)
    elsewhere = bench.path("elsewhere", "A002" + suffix)
    for path in (original, beside, alone, elsewhere):
        shutil.copyfile(bench.rendered, path)
    clip = bench.import_file(original)
    linked = bridge.call(clip, "GetClipProperty", "Proxy Media Path")
    other = bench.import_file(alone)
    facts = {
        "linked_by_import": same_file(linked, beside),
        "link_accepted": bool(bridge.call(other, "LinkProxyMedia", elsewhere)),
    }
    linked = bridge.call(other, "GetClipProperty", "Proxy Media Path")
    facts["linked_by_call"] = same_file(linked, elsewhere)
    needed = list(facts)
    # Only recorded: Banc leaves a clip with a proxy alone.
    copy = bench.path("copy", "A002" + suffix)
    shutil.copyfile(alone, copy)
    bridge.call(other, "ReplaceClip", copy)
    linked = bridge.call(other, "GetClipProperty", "Proxy Media Path")
    facts["kept_by_replace_clip"] = same_file(linked, elsewhere)
    return verdict(facts, *needed)


class BenchSession(rushes.Session):
    """The temporary project, whatever the library."""

    def __init__(self, bench):
        self.resolve = bench.resolve
        self.manager = bench.manager
        self.project = bench.project
        self.pool = bench.pool
        self.library = bridge.Library(bench.manager, None)
        self.wanted = bridge.need(bench.project, "GetUniqueId")

    def elsewhere(self):
        # Fails while Resolve hides it, as for the team's.
        bridge.current_database(self.manager)
        current = bridge.call(self.manager, "GetCurrentProject")
        is_here = current is not None and bridge.need(current, "GetUniqueId") == self.wanted
        return None if is_here else "other_project"


def check_media_storage(bench):
    """The images of a sequence, that Resolve lists one by one, come in as one clip."""
    names = [f"shot.{number:04d}.png" for number in range(1, IMAGES_OF_A_SEQUENCE + 1)]
    for name in names:
        write_image(bench.path("card", name), 64, 64)
    with open(bench.path("card", "notes.xml"), "w", encoding="utf-8") as file:
        file.write("<x/>")
    storage = bridge.need(bench.resolve, "GetMediaStorage")
    folder = os.path.dirname(bench.path("card", "file"))
    listed = [os.path.basename(entry) for entry in rushes.media_entries(storage, folder)]
    session = BenchSession(bench)
    part = {"folder": folder, "deep": True, "bins": ["card"], "files": names, "fresh": names}
    known = rushes.Known(bench.project, [folder])
    wanted = rushes.sort_entries(session, part, known).wanted
    facts = {
        # Recorded: how Resolve writes them. These names are the test's.
        "listed": listed,
        "only_media": bool(listed) and all(name.endswith(".png") for name in listed),
        "one_entry": len(wanted) == 1,
    }
    place = rushes.Place(session)
    try:
        # More than one if Resolve refused the sequence.
        _, given = rushes.import_folder(session, part, wanted, time.monotonic() + 10)
        facts["given"] = len(given)
        clips = bridge.call(rushes.bin_of(session, part["bins"]), "GetClipList") or []
    finally:
        place.restore()
    paths = [bridge.clip_path(clip) or "" for clip in clips]
    facts["one_clip"] = len(clips) == 1
    facts["path_names_all"] = any(len(rushes.files_of(path)) == len(names) for path in paths)
    known = rushes.Known(bench.project, [folder])
    found = rushes.sort_entries(session, part, known)
    facts["found_again"] = found.wanted == [] and found.already > 0
    return verdict(facts, "only_media", "one_entry", "one_clip", "path_names_all", "found_again")


def check_asset_bins(bench):
    """Sounds and images come into bins like their folders, and only once."""
    write_tone(bench.path("film", "Audio", "Voix", "tone.wav"), 1, 440)
    write_image(bench.path("film", "Graphics", "logo.png"), 64, 64)
    root = os.path.dirname(bench.path("film", "file"))
    names = {"Audio/Voix": "tone.wav", "Graphics": "logo.png"}
    session = BenchSession(bench)
    before = bridge.call(bench.pool, "GetCurrentFolder")
    place = rushes.Place(session)
    facts = {"listed": True, "in_its_bin": True, "found_again": True}
    try:
        for folder, name in names.items():
            part = {
                "folder": os.path.join(root, *folder.split("/")),
                "deep": False,
                "bins": folder.split("/"),
                "files": [f"{folder}/{name}"],
                "fresh": [f"{folder}/{name}"],
            }
            known = rushes.Known(bench.project, [root])
            wanted = rushes.sort_entries(session, part, known).wanted
            facts["listed"] = facts["listed"] and len(wanted) == 1
            rushes.import_folder(session, part, wanted, time.monotonic() + 10)
            clips = bridge.call(rushes.bin_of(session, part["bins"]), "GetClipList") or []
            there = [bridge.need(clip, "GetName") for clip in clips]
            facts["in_its_bin"] = facts["in_its_bin"] and there == [name]
            known = rushes.Known(bench.project, [root])
            found = rushes.sort_entries(session, part, known)
            again = (found.wanted, found.already) == ([], 1)
            facts["found_again"] = facts["found_again"] and again
    finally:
        place.restore()
    now = bridge.call(bench.pool, "GetCurrentFolder")
    facts["person_left_in_place"] = bridge.need(now, "GetName") == bridge.need(before, "GetName")
    return verdict(facts, *facts)


def check_import_beside(bench):
    """Files that come in by themselves leave the bin and the clip of a person as they were."""
    names = [f"beside{number:02d}.wav" for number in range(FILES_BESIDE)]
    for name in names:
        write_tone(bench.path("beside", name), 1, 440)
    folder = os.path.dirname(bench.path("beside", "file"))
    session = BenchSession(bench)
    root = bridge.need(bench.pool, "GetRootFolder")
    bridge.call(bench.pool, "SetCurrentFolder", root)
    write_tone(bench.path("originals", "selected.wav"), 1, 440)
    clip = bench.import_file(bench.path("originals", "selected.wav"))
    facts = {
        "selection_is_told": bridge.has(bench.pool, "GetSelectedClips"),
        "selection_can_be_set": bridge.has(bench.pool, "SetSelectedClip"),
        "bins_have_identifiers": bridge.has(root, "GetUniqueId"),
    }
    if facts["selection_can_be_set"]:
        bridge.call(bench.pool, "SetSelectedClip", clip)
    glance = rushes.Glance(session)
    part = {"folder": folder, "deep": False, "bins": ["beside"], "files": names, "fresh": names}
    wanted = rushes.sort_entries(session, part, rushes.Known(bench.project, [folder])).wanted
    before = time.monotonic()
    ours, given = rushes.import_folder(session, part, wanted, before + 60)
    # Recorded: what a batch costs, and what the change of bin does.
    facts["milliseconds_per_file"] = round(1000 * (time.monotonic() - before) / len(names))
    facts["selected_after_the_import"] = len(rushes.selected_clips(session))
    facts["all_given"] = len(given) == len(names)
    facts["shown_bin_is_known"] = not rushes.has_moved(session, ours)
    glance.restore(ours)
    now = bridge.call(bench.pool, "GetCurrentFolder")
    facts["bin_kept"] = bridge.need(now, "GetName") == bridge.need(root, "GetName")
    selected = [bridge.need(one, "GetMediaId") for one in rushes.selected_clips(session)]
    facts["clip_kept"] = selected == [bridge.need(clip, "GetMediaId")]
    return verdict(facts, "all_given", "shown_bin_is_known", "bin_kept", "clip_kept")


def check_clip_metadata(bench):
    """What the camera wrote goes in the empty fields of a clip, and changes nothing else."""
    path = bench.path("metadata", "image.png")
    write_image(path, 64, 64)
    clip = bench.import_file(path)
    session = BenchSession(bench)
    before = bridge.given_to(clip)
    bridge.call(clip, "SetMetadata", "Scene", "typed")
    wanted = {**METADATA, "Scene": "12"}
    refused = set()
    rushes.fill_metadata(session, clip, wanted, refused)
    now = bridge.call(clip, "GetMetadata") or {}
    after = bridge.given_to(clip)
    facts = {
        "typed_stays": now.get("Scene") == "typed",
        "nothing_else_changed": all(
            before[name] == after[name] for name in ("reads", "properties", "name")
        ),
        # Recorded: names of Resolve, that Banc has from other programs only.
        "refused": sorted(refused),
        "not_read_back": sorted(name for name in METADATA if not now.get(name)),
        "changed_by_resolve": sorted(
            name for name, value in METADATA.items() if now.get(name) not in (None, "", value)
        ),
    }
    facts["written"] = len(facts["not_read_back"]) < len(METADATA)
    return verdict(facts, "typed_stays", "nothing_else_changed", "written")


def check_clip_notes(bench):
    """A good take and a few words go on a clip and off again, and change nothing else."""
    path = bench.path("notes", "image.png")
    write_image(path, 64, 64)
    clip = bench.import_file(path)
    session = BenchSession(bench)
    before = bridge.given_to(clip)
    order = {"path": bridge.clip_path(clip), "good": True, "text": "good, to the end"}
    order.update(our_flag=False, our_text="")
    done = notes.place_note(session, clip, order)
    during = bridge.given_to(clip)
    nothing = {"path": order["path"], "good": False, "text": ""}
    nothing.update(our_flag=done["flag"], our_text=done["text"])
    undone = notes.place_note(session, clip, nothing)
    facts = {
        "placed": done["state"] == "placed",
        "taken_away": undone["state"] == "placed",
        "nothing_else_changed": before == bridge.given_to(clip)
        and before["properties"] == during["properties"]
        and before["name"] == during["name"],
    }
    # Recorded: how Resolve writes its own mark of a good take.
    if bridge.call(clip, "SetMetadata", "Good Take", "1"):
        facts["good_take_reads"] = str((bridge.call(clip, "GetMetadata") or {}).get("Good Take"))
    return verdict(facts, "placed", "taken_away", "nothing_else_changed")


def render_as_banc_does(bench, session, request, facts):
    """Prepares, starts and follows the job of a proxy. False if Resolve does
    not answer again after it: then nothing more is changed."""
    project = session.project
    started = rushes.prepare(session, request)
    facts["prepared"] = isinstance(started, dict)
    if not facts["prepared"]:
        facts["refused"] = started
        return True
    before = time.monotonic()
    facts["saved_before"] = rushes.settle(session)
    facts["seconds_to_settle"] = round(time.monotonic() - before, 2)
    facts["started"] = bool(bridge.call(project, "StartRendering", [started["JobId"]]))
    if not wait_for_render(bench, started["JobId"], facts):
        return False
    output = request["output"]
    files = [os.path.join(output, name) for name in os.listdir(output)]
    facts["one_file"] = len(files) == 1
    if files:
        clip = rushes.find_clip(project, request["clip"])
        folder = rushes.bin_of(session, [request["tag"]])
        known = {bridge.need(one, "GetMediaId") for one in bridge.pool_clips(project)}
        facts["compared"] = rushes.compare(session, folder, clip, files[0], known)
        facts["same_media"] = facts["compared"] == "same"
    return True


def check_proxy_command(bench):
    """Makes a proxy beside a job and settings that must not change."""
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the rendered file"}
    original = bench.path("originals", "B001" + os.path.splitext(bench.rendered)[1])
    shutil.copyfile(bench.rendered, original)
    clip = bench.import_file(original)
    project = bench.project
    facts = {}
    theirs = bench.add_job(facts)
    session = BenchSession(bench)
    output = os.path.dirname(bench.path("proxies", "Proxy", "file"))
    tag = "Banc proxy check"
    request = {
        "tag": tag,
        "clip": bridge.need(clip, "GetMediaId"),
        "path": bridge.clip_path(clip),
        "output": output,
        "codec": "DNXHRLB",
        "width": 960,
        "height": 540,
    }
    before = bridge.call(project, "GetRenderJobList") or []
    fields = sorted(before[0]) if before else []
    facts = {"tries_to_add_the_job": facts["tries_to_add_the_job"]}
    facts.update(their_job_added=bool(theirs), job_fields=fields)
    if not render_as_banc_does(bench, session, request, facts):
        return DIFFERS, facts
    facts["cleaned"] = rushes.clean(session, tag, output) == "clean"
    facts["queue_unchanged"] = bridge.call(project, "GetRenderJobList") == before
    needed = ("prepared", "saved_before", "started", "finished_in_time")
    needed += ("percentage_complete", "one_file")
    if not facts["prepared"]:
        return DIFFERS, facts
    return verdict(facts, *needed, "same_media", "cleaned", "queue_unchanged")


def check_render_command(bench):
    """Renders a timeline by its name with a preset by its name, as for the queue of the team."""
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the timeline and the format of the render"}
    project = bench.project
    name, preset = "Banc 16-9", "Banc render check"
    bench.timeline(name, bench.import_file(bench.path("media", "still.png")))
    others = [one for one in renders.timelines_of(project) if bridge.call(one, "GetName") != name]
    bridge.call(project, "SetCurrentTimeline", others[0])
    facts = {
        "preset_saved": bool(bridge.call(project, "SaveAsNewRenderPreset", preset)),
        "preset_listed": preset in renders.presets_of(project),
        # Banc closes a Resolve that it started, with this.
        "quit_exists": bridge.has(bench.resolve, "Quit"),
    }
    session = BenchSession(bench)
    output = os.path.dirname(bench.path("asked", "file"))
    request = {"timeline": name, "preset": preset, "folder": output, "file": "asked"}
    job = renders.prepare(session, request)
    facts["prepared"] = isinstance(job, dict)
    if facts["prepared"]:
        facts["saved_before"] = rushes.settle(session)
        facts["started"] = bool(bridge.call(project, "StartRendering", [job["JobId"]]))
        recorded = {}
        back = wait_for_render(bench, job["JobId"], recorded)
        for fact in ("finished_in_time", "percentage_complete", "answers_after"):
            facts[fact] = recorded[fact]
        if not back:
            return DIFFERS, facts
        facts["one_file"] = len(os.listdir(output)) == 1
        bridge.call(project, "DeleteRenderJob", job["JobId"])
    else:
        facts["refused"] = job
    facts["preset_deleted"] = bool(bridge.call(project, "DeleteRenderPreset", preset))
    if not facts["prepared"]:
        return DIFFERS, facts
    return verdict(facts, *facts)


def check_review(bench):
    """Puts a drawing and a marker in a timeline as Banc does, turns the track
    off, then takes everything away."""
    still = bench.import_file(bench.path("media", "still.png"))
    timeline = bench.timeline("Banc review check", still)
    picture = bench.path("Graphics", bridge.REVIEW_TRACK, "comment-1-1920x1080.png")
    write_image(picture)
    session = BenchSession(bench)
    before = review.others_of(timeline)
    start, length, custom = 5, 7, "banc-review:1:0a"
    request = {
        "bins": ["Graphics", bridge.REVIEW_TRACK],
        "pictures": [{"path": picture, "start": start, "length": length}],
        "markers": [
            {
                "frame": start,
                "color": "Red",
                "name": "Banc",
                "note": "one\n\ntwo",
                "custom": custom,
                "instead": None,
            }
        ],
    }
    added = review.add_to(session, timeline, request)
    facts = {"state": added["state"]}
    if added["state"] != "added":
        return DIFFERS, facts
    facts["picture"], facts["marker"] = added["pictures"] == [True], added["markers"] == [True]
    ours = [track for track in review.tracks_of(timeline) if track.pictures]
    # Recorded: the length that Resolve gives to a still that asked for this one.
    spans = [review.span_of(timeline, item) for track in ours for item in track.pictures]
    facts["asked"], facts["got"] = [start, start + length], [list(span) for span in spans]
    facts["track_named"] = [track.named for track in ours] == [True]
    marker = review.markers_of(timeline).get(start) or {}
    # Banc tells by the text whether a person changed a marker.
    facts["text_unchanged"] = marker.get("note") == "one\n\ntwo" and marker.get("color") == "Red"
    facts["shows"] = bridge.review_shown(bench.project) is not None
    facts["others_unchanged"] = review.others_of(timeline) == before
    facts["hidden"] = review.hide(session, [timeline])
    facts["track_turned_off"] = bridge.review_shown(bench.project) is None
    removed = review.remove_from(session, timeline, request)
    facts["removed"] = removed == {"state": "removed", "kept": 0, "left": 0}
    facts["as_before"] = review.others_of(timeline) == before
    needed = ("picture", "marker", "track_named", "text_unchanged", "shows", "others_unchanged")
    return verdict(facts, *needed, "hidden", "track_turned_off", "removed", "as_before")


def check_existing_media(bench):
    """What brings a project into Banc: the whole Media Pool, files compared, clips
    that follow their copy with a proxy, or without the file they had."""
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the rendered file"}
    suffix = os.path.splitext(bench.rendered)[1]
    names = ("own", "copy", "proxy", "proxy-copy", "gone", "found")
    files = {name: bench.path("existing", name, "C001" + suffix) for name in names}
    for file in files.values():
        shutil.copyfile(bench.rendered, file)
    session = BenchSession(bench)
    clip, gone = bench.import_file(files["own"]), bench.import_file(files["gone"])
    bench.timeline("existing", clip)
    bridge.call(clip, "LinkProxyMedia", files["proxy"])
    os.remove(files["gone"])
    listed = {one["id"]: one for one in media.media_of(bench.project)["clips"]}
    own = listed.get(bridge.need(clip, "GetMediaId"), {})

    def compare(which, file):
        order = {
            "clip": bridge.need(which, "GetMediaId"),
            "path": bridge.clip_path(which),
            "file": file,
            "exact": True,
        }
        request = {"tag": "Banc media check", "files": [order], "seconds": 30}
        return media.compare_files(session, request)[0]

    def replace(which, file, **more):
        order = {
            "id": bridge.need(which, "GetMediaId"),
            "from": bridge.clip_path(which),
            "to": file,
            **more,
        }
        return bridge.replace_clip(bench.project, which, order, lambda: True)

    facts = {
        "listed": same_file(own.get("path"), files["own"]),
        "proxy_listed": same_file(own.get("proxy"), files["proxy"]),
        "copy": compare(clip, files["copy"]),
        # Recorded: what Resolve remembers of a file that is gone, and says of a sound.
        "file_gone": compare(gone, files["found"]),
        "sound": compare(bench.tone, bench.path("media", "tone.wav")),
        "nothing_left": not any(
            bridge.need(one, "GetName") == "Banc media check"
            for one in bridge.call(bridge.need(bench.pool, "GetRootFolder"), "GetSubFolderList")
            or []
        ),
        "with_proxy": replace(
            clip, files["copy"], proxy={"from": own.get("proxy"), "to": files["proxy-copy"]}
        ),
        "without_file": replace(gone, files["found"], offline=True),
    }
    facts["same"] = facts["copy"] == "same"
    facts["proxy_followed"] = facts["with_proxy"] == "replaced"
    facts["file_found_again"] = facts["without_file"] == "replaced"
    needed = ("listed", "proxy_listed", "same", "nothing_left", "proxy_followed")
    return verdict(facts, *needed, "file_found_again")


def render_small(bench, facts):
    """The first timeline that was rendered, in half its size: a proxy of it. None if not."""
    project = bench.project
    count = int(bridge.need(project, "GetTimelineCount"))
    timelines = [bridge.need(project, "GetTimelineByIndex", n) for n in range(1, count + 1)]
    still = next((one for one in timelines if bridge.need(one, "GetName") == "still"), None)
    if still is None:
        return None
    output = os.path.dirname(bench.path("small", "file"))
    bridge.call(project, "SetCurrentTimeline", still)
    bridge.call(project, "SetCurrentRenderMode", 0)
    settings = {"TargetDir": output, "CustomName": "small", "SelectAllFrames": True}
    bridge.call(project, "SetRenderSettings", settings)
    bridge.call(project, "SetRenderSettings", {"FormatWidth": 960, "FormatHeight": 540})
    job = bench.add_job(facts)
    if not job or not bridge.call(project, "StartRendering", [job]):
        return None
    wait_for_render(bench, job, facts)
    files = [os.path.join(root, name) for root, _, names in os.walk(output) for name in names]
    return files[0] if files else None


class ByReplacing(links.Link):
    """The other way to an original, for a Resolve without the function."""

    def go(self):
        bridge.call(self.clip, "ReplaceClip", self.order["original"])
        bridge.call(self.clip, "LinkProxyMedia", self.order["proxy"])


def check_link_originals(bench):
    """A clip made from its proxy gets its original, larger, and no timeline changes.

    Recorded: whether this Resolve has `LinkFullResolutionMedia`, and what is
    left on the clip after it alone. Then the command of Banc and its way
    back, and the same with `ReplaceClip` and `LinkProxyMedia`.
    """
    if bench.rendered is None:
        return NOT_TRIED, {"reason": "needs the rendered file"}
    facts = {}
    small = render_small(bench, facts)
    if small is None:
        return NOT_TRIED, dict(facts, reason="needs a second render")
    suffix = os.path.splitext(bench.rendered)[1]
    orders, clips = [], []
    for number in range(1, 4):
        name = f"P00{number}{suffix}"
        proxy, original = bench.path("shoot", "Proxy", name), bench.path("shoot", name)
        shutil.copyfile(small, proxy)
        clip = bench.import_file(proxy)
        # After the import: Resolve must not see it before.
        shutil.copyfile(bench.rendered, original)
        clips.append(clip)
        orders.append(
            {
                "id": bridge.need(clip, "GetMediaId"),
                "from": bridge.clip_path(clip),
                "original": original,
                "proxy": proxy,
            }
        )
    bench.timeline("shoot", clips[0])
    bridge.call(bench.pool, "AppendToTimeline", clips[1:])
    items = [item for *_, item in bridge.items_of(bench.project, {one["id"] for one in orders})]
    facts["zoom_given"] = all([bool(links.read(one, "SetProperty", "ZoomX", 1.2)) for one in items])
    facts["color_given"] = all([bool(bridge.call(one, "SetClipColor", "Orange")) for one in clips])
    facts["item_read"] = sorted(links.read(items[0], "GetProperty") or {}) if items else []
    session = BenchSession(bench)
    known = {one["id"]: clip for one, clip in zip(orders, clips)}
    folder = rushes.bin_of(session, [links.TAG])
    try:
        fresh = [
            links.look_at(session, folder, orders[0][name], known, clips[0])
            for name in ("proxy", "original")
        ]
    finally:
        media.clean(session, links.TAG, [orders[0][name] for name in ("proxy", "original")])
    facts["same_frames"] = fresh[0][1] and fresh[1][1]
    # Recorded, for the framing.
    facts["sizes"] = [one and one.size for one, _ in fresh]
    facts["sounds"] = [one and one.sound for one, _ in fresh]
    timelines = bridge.Timelines(bench.project, set(known), links.look_of)
    look = {name: one for name, (one, _) in zip(("small", "large"), fresh)}

    alone = clips[0]
    facts["has_the_function"] = bridge.has(alone, "LinkFullResolutionMedia")
    if facts["has_the_function"]:
        answer = links.read(alone, "LinkFullResolutionMedia", orders[0]["original"])
        change = links.Link(alone, orders[0], **look)
        facts["alone"] = {
            "answer": repr(answer),
            "on_original": change.is_on_original(),
            "proxy_linked": change.has_proxy(orders[0]["proxy"]),
            "timelines_unchanged": not timelines.moved(),
            "name": bridge.need(alone, "GetName"),
            "start": bridge.call(alone, "GetClipProperty", "Start TC"),
            "size": bridge.call(alone, "GetClipProperty", "Resolution"),
        }
    for name, how, number in (("command", links.Link, 1), ("by_replacing", ByReplacing, 2)):
        change = how(clips[number], orders[number], **look)
        facts[name] = bridge.replace_together([change], lambda: True, timelines)[0]
        facts[name + "_linked"] = facts[name] == "replaced"
        change.go_back()
        facts[name + "_back"] = change.is_as_before() and not timelines.moved()
    needed = ("same_frames", "color_given", "command_linked", "command_back")
    return verdict(facts, *needed, "by_replacing_linked", "by_replacing_back")


def check_drp_version(bench):
    """The version of Resolve that a .drp says it comes from: Banc reads it before it
    imports one, and goes on without it."""
    name, path = bridge.need(bench.project, "GetName"), bench.path("version", "1.drp")
    if not bridge.call(bench.manager, "SaveProject"):
        return NOT_TRIED, {"reason": "the temporary project could not be saved"}
    bridge.call(bench.manager, "ExportProject", name, path, True)
    facts = {"exported": os.path.isfile(path), "is_zip": zipfile.is_zipfile(path)}
    if not facts["is_zip"]:
        return DIFFERS, facts
    with zipfile.ZipFile(path) as archive:
        # Recorded: the names of the files are Resolve's own.
        facts["files"] = sorted(one for one in archive.namelist() if "/" not in one)[:10]
        content = archive.read("project.xml")[:4096] if "project.xml" in facts["files"] else b""
    found = re.search(rb'DbAppVer="([0-9.]+)"', content)
    facts["version"] = found.group(1).decode("ascii") if found else None
    ours = str(bridge.need(bench.resolve, "GetVersionString"))
    facts["same_version"] = bool(found) and ours.startswith(
        ".".join(facts["version"].split(".")[:2])
    )
    return verdict(facts, "exported", "same_version")


def check_current_database(bench):
    """The type and the address decide whether Banc looks at a project."""
    database = bridge.current_database(bench.manager)
    facts = {
        "type": str(database["type"]),
        "type_known": database["type"] in ("Disk", "PostgreSQL"),
        "named": bool(database["name"]),
        "address_given": database["address"] is not None,
        "shared": bridge.is_shared(database),
    }
    facts["address_as_expected"] = facts["address_given"] == (facts["type"] == "PostgreSQL")
    return verdict(facts, "type_known", "named", "address_as_expected")


def check_settings_with_a_timeline(bench):
    """Recorded only: Banc does not touch these once a project holds something."""
    before = bridge.call(bench.project, "GetSetting", "timelineFrameRate")
    facts = {
        "has_timeline": int(bridge.need(bench.project, "GetTimelineCount")) > 0,
        "blank": bridge.is_blank(bench.project),
        "frame_rate": bridge.apply_setting(bench.project, "timelineFrameRate", "24"),
    }
    if before:
        bridge.call(bench.project, "SetSetting", "timelineFrameRate", str(before))
    return (WORKS if facts["has_timeline"] and not facts["blank"] else DIFFERS), facts


def check_project_name(bench):
    """A name belongs to one project, and a renamed project keeps its identifier."""
    name = bridge.need(bench.project, "GetName")
    identifier = bridge.need(bench.project, "GetUniqueId")
    other = name + " renamed"
    facts = {"listed": bridge.is_in_library(bench.manager, name)}
    facts["renamed"] = bool(bridge.call(bench.project, "SetName", other))
    facts["name_read_back"] = bridge.call(bench.project, "GetName") == other
    facts["listed_under_new_name"] = other in bridge.project_names(bench.manager)
    facts["id_kept"] = bridge.call(bench.project, "GetUniqueId") == identifier
    # Banc counts on it to notice a project created twice.
    facts["same_name_refused"] = bridge.call(bench.manager, "CreateProject", other) is None
    current = bridge.need(bench.manager, "GetCurrentProject")
    facts["still_open"] = bridge.call(current, "GetUniqueId") == identifier
    facts["renamed_back"] = bool(bridge.call(bench.project, "SetName", name))
    return verdict(facts, *facts)


def check_open_project(bench):
    """Leaves the temporary project and opens it again, found by its identifier."""
    name = bridge.need(bench.project, "GetName")
    identifier = bridge.need(bench.project, "GetUniqueId")
    if not bridge.call(bench.manager, "SaveProject"):
        return NOT_TRIED, {"reason": "the temporary project could not be saved"}
    facts = {
        "closed": bool(bridge.call(bench.manager, "CloseProject", bench.project)),
        "blank_when_closed": bridge.keep_open(bench.manager, False) is None,
    }
    project = bridge.call(bench.manager, "LoadProject", name)
    facts["loaded"] = project is not None
    if project is None:
        return DIFFERS, facts
    bench.project = project
    bench.pool = bridge.need(project, "GetMediaPool")
    facts["id_kept"] = bridge.need(project, "GetUniqueId") == identifier
    return verdict(facts, *facts)


def drp_content(path):
    """What a .drp holds, without its dates. The whole file if it is not a zip."""
    if not zipfile.is_zipfile(path):
        with open(path, "rb") as file:
            return file.read()
    with zipfile.ZipFile(path) as archive:
        return sorted((one.filename, one.file_size, one.CRC) for one in archive.infolist())


def same_export(first, second):
    there = os.path.isfile(first) and os.path.isfile(second)
    return there and drp_content(first) == drp_content(second)


def drp_differences(first, second):
    """The files of Resolve that are not the same in two .drp, by their name."""
    if not (os.path.isfile(second) and zipfile.is_zipfile(first) and zipfile.is_zipfile(second)):
        return []
    names = {entry[0] for entry in set(drp_content(first)) ^ set(drp_content(second))}
    # A folder may have the name of a bin or of a timeline.
    return sorted({name if "/" not in name else "in a folder" for name in names})


def check_versions(bench):
    """Exports the temporary project several times, and brings it back beside itself.

    Banc compares two exports to know whether something changed. What it finds
    is only recorded: a difference costs a version, and never misses a change.
    `same_content_twice` is of the project open, then closed,
    `same_content_closed` of the closed one twice, and `same_content_reopened`
    with an opening in between, which is what a person does who changes
    nothing. `new_id` false means that a restored project passes for the
    original by its identifier.
    """
    manager = bench.manager
    name = bridge.need(bench.project, "GetName")
    identifier = bridge.need(bench.project, "GetUniqueId")
    timelines = int(bridge.need(bench.project, "GetTimelineCount"))
    if not bridge.call(manager, "SaveProject"):
        return NOT_TRIED, {"reason": "the temporary project could not be saved"}
    first, second, third, last = (bench.path("versions", f"{n}.drp") for n in range(1, 5))
    facts = {"exported_open": bool(bridge.call(manager, "ExportProject", name, first, True))}
    bridge.call(manager, "CloseProject", bench.project)
    facts["exported_closed"] = bool(bridge.call(manager, "ExportProject", name, second, True))
    facts["files_written"] = os.path.isfile(first) and os.path.isfile(second)
    facts["still_closed"] = bridge.keep_open(manager, False) is None
    if facts["files_written"]:
        facts["is_zip"] = zipfile.is_zipfile(first)
        facts["same_content_twice"] = drp_content(first) == drp_content(second)
        facts["parts_that_differ"] = drp_differences(first, second)
        bridge.call(manager, "ExportProject", name, third, True)
        facts["same_content_closed"] = same_export(second, third)
    restored = name + " restored"
    facts["imported"] = bool(bridge.call(manager, "ImportProject", second, restored))
    facts["listed"] = restored in bridge.project_names(manager)
    facts["not_opened_by_import"] = bridge.keep_open(manager, False) is None
    copy = bridge.call(manager, "LoadProject", restored)
    if copy is not None:
        facts["new_id"] = bridge.need(copy, "GetUniqueId") != identifier
        facts["timelines_kept"] = int(bridge.need(copy, "GetTimelineCount")) == timelines
        paths = [bridge.clip_path(clip) for clip in bridge.pool_clips(copy)]
        facts["media_paths_kept"] = any(
            same_file(path, bench.path("media", "tone.wav")) for path in paths
        )
    project = bridge.call(manager, "LoadProject", name)
    facts["copy_deleted"] = bool(bridge.call(manager, "DeleteProject", restored))
    if project is None:
        return DIFFERS, facts
    bridge.call(manager, "CloseProject", project)
    bridge.call(manager, "ExportProject", name, last, True)
    facts["same_content_reopened"] = same_export(second, last)
    facts["parts_changed_by_opening"] = drp_differences(second, last)
    project = bridge.need(manager, "LoadProject", name)
    bench.project = project
    bench.pool = bridge.need(project, "GetMediaPool")
    recorded = ("is_zip", "parts_that_differ", "parts_changed_by_opening")
    needed = [key for key in facts if key not in recorded and not key.startswith("same_content")]
    return (WORKS if copy is not None and all(facts[key] for key in needed) else DIFFERS), facts


def address_form(entry):
    """How Resolve writes the address of a library, without the address."""
    address = entry.get("IpAddress")
    if not address:
        return "missing"
    if address in ("127.0.0.1", "127.0.0.2"):
        return "as_expected"
    return "with_port" if ":" in address else "other"


def check_select_library(bench):
    """Finds the current library in Resolve's list, and selects it again.

    That is what joining the team's library does, without leaving the user's.
    It closes the temporary project, so this check is the last one.
    """
    wanted = bridge.current_database(bench.manager)
    listed = bridge.call(bench.manager, "GetDatabaseList") or []
    entry = next((one for one in listed if bridge.describe_database(one) == wanted), None)
    facts = {
        "list_given": bool(listed),
        "current_in_list": entry is not None,
        "address_form": address_form(bridge.need(bench.manager, "GetCurrentDatabase")),
    }
    if entry is None:
        return DIFFERS, facts
    facts["fields"] = sorted(entry)
    if not bridge.call(bench.manager, "SaveProject"):
        return NOT_TRIED, {"reason": "the temporary project could not be saved"}
    facts["accepted"] = bool(bridge.call(bench.manager, "SetCurrentDatabase", entry))
    facts["still_current"] = bridge.current_database(bench.manager) == wanted
    # Recorded: Resolve may open its project without a name, which counts as none.
    facts["no_project_after"] = bridge.call(bench.manager, "GetCurrentProject") is None
    facts["nothing_to_keep_after"] = bridge.keep_open(bench.manager, False) is None
    needed = ("current_in_list", "accepted", "still_current", "nothing_to_keep_after")
    return verdict(facts, *needed)


# In this order: some use what an earlier one left in the workbench.
CHECKS = (
    ("project_id", check_project_id),
    ("project_settings", check_project_settings),
    ("color_settings", check_color_settings),
    ("foreign_folder", check_foreign_folder),
    ("collaboration_setting", check_collaboration_setting),
    ("new_clips", check_new_clips),
    ("timeline_items", check_timeline_items),
    ("replace_clip", check_replace_clip),
    ("replace_command", check_replace_command),
    ("replace_open_file", check_replace_open_file),
    ("timeline_sources", check_timeline_sources),
    ("proxy_format", check_proxy_format),
    ("render", check_render),
    ("render_queue", check_render_queue),
    ("proxy_link", check_proxy_link),
    ("media_storage", check_media_storage),
    ("asset_bins", check_asset_bins),
    ("import_beside", check_import_beside),
    ("clip_metadata", check_clip_metadata),
    ("clip_notes", check_clip_notes),
    ("proxy_command", check_proxy_command),
    ("render_command", check_render_command),
    ("review", check_review),
    ("existing_media", check_existing_media),
    ("link_originals", check_link_originals),
    ("drp_version", check_drp_version),
    ("current_database", check_current_database),
    ("settings_with_a_timeline", check_settings_with_a_timeline),
    ("project_name", check_project_name),
    ("open_project", check_open_project),
    ("versions", check_versions),
    # These two last: the next one asks everything of Resolve during a render, and
    # must not be the cause of what an other check finds.
    ("during_render", check_during_render),
    ("select_library", check_select_library),
)


def answers_again(manager):
    """Waits until Resolve says which library is open, as after a render."""
    return until(lambda: bridge.call(manager, "GetCurrentDatabase") is not None, TIME_TO_ANSWER)


def let_renders_end(manager, project):
    """Waits for the real end of what a check started: before that, Resolve
    saves, closes and deletes nothing. False if it does not answer again."""
    if bridge.is_rendering(project) and not bridge.wait_for_end(project, TIME_TO_END):
        bridge.stop_rendering(project)
    return bool(answers_again(manager))


def run_checks(bench, trace):
    deadline = time.monotonic() + TIME_FOR_CHECKS
    results = []
    stuck = False
    for name, function in CHECKS:
        if stuck:
            status, facts = NOT_TRIED, {"reason": "Resolve hides its library: see library_lost"}
        elif time.monotonic() > deadline:
            status, facts = NOT_TRIED, {"reason": "out of time"}
        else:
            trace.check = name
            try:
                status, facts = function(bench)
            except Exception as error:
                status, facts = FAILED, {"error": bridge.describe_error(error)}
            stuck = not attempt(let_renders_end, bench.manager, bench.project)
        results.append({"name": name, "status": status, "facts": facts})
    for name, reason in NOT_TRIED_HERE:
        results.append({"name": name, "status": NOT_TRIED, "facts": {"reason": reason}})
    return results


def attempt(function, *args):
    """For the cleanup: a step that fails does not prevent the next ones."""
    try:
        return function(*args)
    except Exception:
        return None


def until(function, seconds=TIME_TO_LET_GO):
    """Tries again for a few seconds: Resolve may still hold what it had open."""
    deadline = time.monotonic() + seconds
    while True:
        done = attempt(function)
        if done or time.monotonic() > deadline:
            return done
        time.sleep(0.5)


def our_projects(manager):
    """In all the folders. What was found, if one of them cannot be opened."""
    found = set()

    def look():
        for names in bridge.folders(manager):
            found.update(name for name in names if name.startswith(PREFIX))

    attempt(look)
    return sorted(found)


def is_open(manager, identifier):
    current = bridge.call(manager, "GetCurrentProject")
    return current is not None and bridge.need(current, "GetUniqueId") == identifier


def close(manager, project, identifier):
    if is_open(manager, identifier):
        bridge.call(manager, "CloseProject", project)
    return not is_open(manager, identifier)


def reopen(manager, previous, temporary):
    """Opens the project of the person, wherever it is. Another may have its name."""
    if is_open(manager, previous["id"]):
        return True
    if not is_open(manager, temporary) and bridge.keep_open(manager, False) is not None:
        # The person opened something else meanwhile, perhaps with work in it.
        return False
    for names in bridge.folders(manager):
        if previous["name"] in names:
            bridge.call(manager, "LoadProject", previous["name"])
            if is_open(manager, previous["id"]):
                return True
    return False


def delete(manager, name):
    if bridge.go_to(manager, name):
        bridge.call(manager, "DeleteProject", name)
    return not bridge.is_in_library(manager, name)


def clean_up(manager, project, name, previous):
    """Deletes the temporary project, and only it, then opens the previous one again."""
    identifier = attempt(bridge.need, project, "GetUniqueId")
    if not attempt(let_renders_end, manager, project):
        # A dialog most likely. Anything asked now could wait for its answer,
        # and take the report with it.
        return {
            "dialog_waits": True,
            "temporary_project_deleted": False,
            "previous_project_reopened": None if previous is None else False,
            "leftover_projects": [name],
        }
    until(lambda: close(manager, project, identifier))
    # None when no project was open.
    reopened = (
        None if previous is None else bool(until(lambda: reopen(manager, previous, identifier)))
    )
    # After the other one is open: Resolve has let go of this one.
    until(lambda: delete(manager, name))
    left = our_projects(manager)
    if bridge.has(manager, "GotoRootFolder"):
        attempt(bridge.call, manager, "GotoRootFolder")
    return {
        "dialog_waits": False,
        "temporary_project_deleted": name not in left,
        "previous_project_reopened": reopened,
        # Left by a check that was interrupted. To delete by hand.
        "leftover_projects": left,
    }


def check(_request):
    resolve = bridge.connect()
    manager = bridge.need(resolve, "GetProjectManager")
    report = {
        "python": platform.python_version(),
        "resolve": {
            "product": bridge.need(resolve, "GetProductName"),
            "version": bridge.need(resolve, "GetVersionString"),
        },
    }
    # Fails during a render of the person's: nothing can be saved then.
    bridge.current_database(manager)
    page = attempt(bridge.call, resolve, "GetCurrentPage")
    previous = None
    current = bridge.call(manager, "GetCurrentProject")
    # Creating a project closes this one. The project without a name of a Resolve
    # just started is not saved, which would show a dialog, nor opened again.
    if bridge.keep_open(manager, True) is not None:
        raise bridge.BridgeError(
            bridge.REFUSED,
            "the open project could not be saved: save it in Resolve, then try again",
        )
    if current is not None and bridge.is_in_library(manager, bridge.need(current, "GetName")):
        previous = {
            "id": bridge.need(current, "GetUniqueId"),
            "name": bridge.need(current, "GetName"),
        }
    if bridge.has(manager, "GotoRootFolder"):
        bridge.call(manager, "GotoRootFolder")
    name = PREFIX + uuid.uuid4().hex
    project = bridge.need(manager, "CreateProject", name)
    trace = Trace()
    trace.watch(manager)
    folder = tempfile.mkdtemp(prefix="banc-bridge-check-")
    try:
        try:
            bench = Workbench(resolve, manager, project, folder)
            report["checks"] = run_checks(bench, trace)
        finally:
            report["cleanup"] = clean_up(manager, project, name, previous)
            # When Resolve hid its library outside a render, and after which calls.
            report["library_lost"] = trace.losses
            if page and not report["cleanup"]["dialog_waits"]:
                attempt(bridge.call, resolve, "OpenPage", page)
    finally:
        # After the project is closed: Windows keeps open files.
        shutil.rmtree(folder, ignore_errors=True)
        report["cleanup"]["temporary_files_deleted"] = not os.path.exists(folder)
    return report


def main():
    bridge.answer(check)


if __name__ == "__main__":
    main()

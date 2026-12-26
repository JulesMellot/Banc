"""Shows in a timeline what people said of an export of it.

The part of the bridge behind the comments and the drawings of a review
(docs/resolve-bridge.md). A comment is a marker, known by its custom data. A
drawing is a picture on a video track that Banc adds above the others, known
by its file. Nothing else is moved, changed or deleted: the timeline is read
before and after, and what was just added goes away again if anything else is
not as it was.
"""

import re

import bridge
import rushes

MARK = re.compile(r"^banc-review:\d+(:[0-9a-f]+)?$", re.ASCII)
# Drawings at the same moment go one above the other, up to so many tracks.
MOST_TRACKS = 4
VIDEO = "video"


def items_in(timeline, kind, index):
    return bridge.call(timeline, "GetItemListInTrack", kind, index) or []


def picture_of(item):
    return bridge.review_picture(bridge.call(item, "GetMediaPoolItem"))


class Track:
    """A video track with a picture of Banc's on it."""

    def __init__(self, timeline, index):
        self.index = index
        self.pictures, self.others = [], []
        for item in items_in(timeline, VIDEO, index):
            (self.pictures if picture_of(item) else self.others).append(item)
        self.named = bridge.call(timeline, "GetTrackName", VIDEO, index) == bridge.REVIEW_TRACK

    def is_ours(self):
        """Never by its name alone. Someone may have renamed it, or have put a
        clip of theirs on it: not both."""
        return bool(self.pictures) and (self.named or not self.others)


def tracks_of(timeline):
    count = int(bridge.need(timeline, "GetTrackCount", VIDEO))
    return [Track(timeline, index) for index in range(1, count + 1)]


def markers_of(timeline):
    """Every marker by its frame, counted from the start of the timeline."""
    return {
        int(float(place)): marker
        for place, marker in (bridge.call(timeline, "GetMarkers") or {}).items()
    }


def custom_of(marker):
    custom = marker.get("customData")
    return custom if isinstance(custom, str) and MARK.match(custom) else None


def span_of(timeline, item):
    """Where an item is, from the start of the timeline."""
    start = bridge.frame(timeline, "GetStartFrame")
    return bridge.frame(item, "GetStart") - start, bridge.frame(item, "GetEnd") - start


def others_of(timeline):
    """All that is not Banc's, to be compared. The tracks are counted without
    those of Banc, since theirs go up and down with them."""
    found = []
    for kind in (VIDEO, "audio"):
        rank = 0
        for index in range(1, int(bridge.need(timeline, "GetTrackCount", kind)) + 1):
            items = items_in(timeline, kind, index)
            theirs = [item for item in items if kind != VIDEO or not picture_of(item)]
            if kind == VIDEO and not theirs and Track(timeline, index).is_ours():
                continue
            rank += 1
            name = bridge.call(timeline, "GetTrackName", kind, index)
            enabled = bridge.call(timeline, "GetIsTrackEnabled", kind, index)
            found.append((kind, rank, str(name), str(enabled)))
            for item in theirs:
                clip = bridge.call(item, "GetMediaPoolItem")
                reads = ("GetStart", "GetEnd", "GetSourceStartFrame", "GetSourceEndFrame")
                places = (str(bridge.optional_frame(item, name)) for name in reads)
                identifier = None if clip is None else bridge.need(clip, "GetMediaId")
                found.append((kind, rank, str(identifier), *places))
    for place, marker in markers_of(timeline).items():
        if custom_of(marker) is None:
            found.append(("marker", place, repr(sorted(marker.items(), key=repr))))
    return sorted(found, key=repr), bridge.frame(timeline, "GetEndFrame")


def enter(session, request):
    """The state to answer, None once the timeline is at hand."""
    elsewhere = session.enter()
    if elsewhere is not None:
        return elsewhere, None
    timeline = bridge.call(session.project, "GetCurrentTimeline")
    if timeline is None:
        return "no_timeline", None
    wanted = request.get("timeline")
    if wanted is not None and bridge.need(timeline, "GetUniqueId") != wanted:
        return "other_timeline", None
    return None, timeline


def look(resolve, request):
    """What the open timeline is, and what Banc added to it. Changes nothing."""
    session = rushes.Session(resolve, request)
    state, timeline = enter(session, request)
    if state is not None:
        return {"state": state}
    start = bridge.frame(timeline, "GetStartFrame")

    def setting(name):
        value = bridge.call(timeline, "GetSetting", name)
        return "" if value is None else str(value)

    pictures, tracks = [], []
    for track in tracks_of(timeline):
        for item in track.pictures:
            first, last = span_of(timeline, item)
            name = picture_of(item)
            ours = track.is_ours()
            pictures.append({"name": name, "start": first, "end": last, "ours": ours})
        if track.is_ours():
            enabled = bridge.call(timeline, "GetIsTrackEnabled", VIDEO, track.index)
            tracks.append({"enabled": enabled is not False, "others": len(track.others)})
    found = {
        "state": "found",
        "id": bridge.need(timeline, "GetUniqueId"),
        "name": bridge.need(timeline, "GetName"),
        "start": start,
        "frames": bridge.frame(timeline, "GetEndFrame") - start,
        "rate": setting("timelineFrameRate"),
        "drop_frame": setting("timelineDropFrameTimecode") in ("1", "True", "true"),
        "width": setting("timelineResolutionWidth"),
        "height": setting("timelineResolutionHeight"),
        "markers": [
            {
                "frame": place,
                "color": str(marker.get("color") or ""),
                "name": str(marker.get("name") or ""),
                "note": str(marker.get("note") or ""),
                "custom": custom_of(marker),
            }
            for place, marker in sorted(markers_of(timeline).items())
        ],
        "tracks": tracks,
        "pictures": pictures,
    }
    elsewhere = session.elsewhere()
    return {"state": elsewhere} if elsewhere else found


class Pictures:
    """Puts pictures on the tracks of Banc, and takes them away again."""

    def __init__(self, session, timeline, bins):
        self.session, self.timeline, self.bins = session, timeline, bins
        self.added = []
        # Tracks made by this call, by index: they are on the top.
        self.made = []
        self.clips = []
        self.refused = False

    def clip(self, path):
        """The clip of this file, imported if there is none yet."""
        clips = [one for one in bridge.pool_clips(self.session.project)]
        name = path.replace("\\", "/").rsplit("/", 1)[-1].lower()
        found = next((one for one in clips if bridge.review_picture(one) == name), None)
        if found is not None:
            return found
        folder = rushes.bin_of(self.session, self.bins)
        if folder is None:
            return None
        self.session.change(self.session.pool, "SetCurrentFolder", folder)
        imported = self.session.change(self.session.pool, "ImportMedia", [path]) or []
        self.clips.extend(imported)
        ours = [one for one in imported if bridge.review_picture(one) == name]
        return ours[0] if len(imported) == 1 and ours else None

    def room(self, start, length):
        """The track of Banc's that is free there, or a new one."""
        ours = [one for one in tracks_of(self.timeline) if one.is_ours()]
        for track in ours:
            spans = [span_of(self.timeline, item) for item in track.pictures]
            free = all(last <= start or start + length <= first for first, last in spans)
            if free and track.named and not track.others:
                return track.index
        if len(ours) >= MOST_TRACKS or self.refused:
            return None
        before = int(bridge.need(self.timeline, "GetTrackCount", VIDEO))
        self.session.change(self.timeline, "AddTrack", VIDEO)
        index = int(bridge.need(self.timeline, "GetTrackCount", VIDEO))
        if index != before + 1:
            self.refused = True
            return None
        self.made.append(index)
        self.session.change(self.timeline, "SetTrackName", VIDEO, index, bridge.REVIEW_TRACK)
        if bridge.call(self.timeline, "GetTrackName", VIDEO, index) != bridge.REVIEW_TRACK:
            self.refused = True
            return None
        return index

    def place(self, picture):
        """True once Resolve shows it where it has to be."""
        start, length = picture["start"], picture["length"]
        clip = self.clip(picture["path"])
        if clip is None:
            return False
        track = self.room(start, length)
        if track is None:
            return False
        first = bridge.frame(self.timeline, "GetStartFrame")
        known = {span_of(self.timeline, item) for item in self.items(track)}
        self.session.change(
            self.session.pool,
            "AppendToTimeline",
            [
                {
                    "mediaPoolItem": clip,
                    "startFrame": 0,
                    "endFrame": length - 1,
                    "mediaType": 1,
                    "trackIndex": track,
                    "recordFrame": first + start,
                }
            ],
        )
        # Read back: neither the place nor the length of a still is sure.
        new = [one for one in self.items(track) if span_of(self.timeline, one) not in known]
        self.added += new
        found = [span_of(self.timeline, item) for item in new]
        if len(found) == 1 and found[0][0] == start and 0 < found[0][1] - start <= length + 1:
            return True
        if new:
            self.session.change(self.timeline, "DeleteClips", new, False)
        return False

    def items(self, track):
        return items_in(self.timeline, VIDEO, track)

    def place_all(self, pictures):
        """Which ones are there. All or none if Resolve lacks something: the
        caller then does without pictures."""
        try:
            placed = [self.place(picture) for picture in pictures]
            self.clean()
            return placed
        except bridge.BridgeError:
            if self.session.elsewhere() is not None:
                raise
            self.undo()
            return [False] * len(pictures)

    def undo(self):
        attempt, change = rushes.attempt, self.session.change
        if self.added:
            attempt(change, self.timeline, "DeleteClips", self.added, False)
        attempt(self.clean)
        if self.clips:
            attempt(change, self.session.pool, "DeleteClips", self.clips)

    def clean(self):
        """Without the tracks of this call that hold nothing, from the top."""
        for index in sorted(self.made, reverse=True):
            if not self.items(index):
                self.session.change(self.timeline, "DeleteTrack", VIDEO, index)
        self.made = [index for index in self.made if self.items(index)]


def put_marker(session, timeline, marker):
    """True once the marker is there, as Resolve shows it."""
    old = None
    if marker["instead"] is not None:
        found = {custom_of(one): (place, one) for place, one in markers_of(timeline).items()}
        if marker["instead"] not in found:
            return False
        old = found[marker["instead"]]
        session.change(timeline, "DeleteMarkerByCustomData", marker["instead"])

    def add(place, one):
        color, name, note = (one.get(key) or "" for key in ("color", "name", "note"))
        custom = one.get("custom") or one.get("customData")
        session.change(timeline, "AddMarker", place, color, name, note, 1, custom)
        return (markers_of(timeline).get(place) or {}).get("customData") == custom

    if marker["frame"] not in markers_of(timeline) and add(marker["frame"], marker):
        return True
    if old is not None:
        add(*old)
    return False


def add(resolve, request):
    """Adds pictures and markers to the timeline that was looked at."""
    session = rushes.Session(resolve, request)
    state, timeline = enter(session, request)
    return add_to(session, timeline, request) if state is None else {"state": state}


def add_to(session, timeline, request):
    before = others_of(timeline)
    place = rushes.Place(session)
    work = Pictures(session, timeline, request["bins"])
    markers = []
    try:
        pictures = work.place_all(request["pictures"])
        if others_of(timeline) != before:
            work.undo()
            same = others_of(timeline) == before
            return {"state": "undone" if same else "not_undone"}
        for marker in request["markers"]:
            markers.append(put_marker(session, timeline, marker))
        if others_of(timeline) != before:
            return {"state": "not_undone"}
    finally:
        place.restore()
    return {"state": "added", "pictures": pictures, "markers": markers}


def bin_at(session, names):
    """The bin with this path, None if it is not there."""
    folder = bridge.need(session.pool, "GetRootFolder")
    for name in names:
        children = bridge.call(folder, "GetSubFolderList") or []
        folder = next((one for one in children if bridge.need(one, "GetName") == name), None)
        if folder is None:
            return None
    return folder


def forget_clips(session, names):
    """Without the pictures that no timeline shows any more, and their bin if
    nothing else is in it."""
    clips = [one for one in bridge.pool_clips(session.project) if bridge.review_picture(one)]
    identifiers = {bridge.need(one, "GetMediaId") for one in clips}
    used = {use[3] for use in bridge.uses_of(session.project, identifiers)}
    free = [one for one in clips if bridge.need(one, "GetMediaId") not in used]
    if free:
        session.change(session.pool, "DeleteClips", free)
    folder = bin_at(session, names)
    if folder is not None:
        full = bridge.call(folder, "GetClipList") or bridge.call(folder, "GetSubFolderList")
        if not full:
            session.change(session.pool, "DeleteFolders", [folder])


def remove(resolve, request):
    """Takes away what Banc added to this timeline, and nothing else."""
    session = rushes.Session(resolve, request)
    state, timeline = enter(session, request)
    return remove_from(session, timeline, request) if state is None else {"state": state}


def remove_from(session, timeline, request):
    before = others_of(timeline)
    marks = [custom_of(one) for one in markers_of(timeline).values()]
    for custom in filter(None, marks):
        session.change(timeline, "DeleteMarkerByCustomData", custom)
    kept = 0
    # From the top: the numbers of those below do not change.
    for track in reversed(tracks_of(timeline)):
        if not track.is_ours():
            # Someone put the picture there: it is theirs now.
            kept += len(track.pictures)
            continue
        session.change(timeline, "DeleteClips", track.pictures, False)
        if track.others:
            kept += 1
        elif not items_in(timeline, VIDEO, track.index):
            session.change(timeline, "DeleteTrack", VIDEO, track.index)
    forget_clips(session, request["bins"])
    if others_of(timeline) != before:
        return {"state": "not_undone"}
    left = sum(custom_of(one) is not None for one in markers_of(timeline).values())
    left += sum(len(track.pictures) for track in tracks_of(timeline) if track.is_ours())
    return {"state": "removed", "kept": kept, "left": left}


def hide(session, timelines):
    """In a temporary project, which is deleted after its render: no drawing
    shows, nested timelines included. False if Resolve did not do it."""
    if not any(bridge.review_picture(one) for one in bridge.pool_clips(session.project)):
        return True
    return all([hide_in(session, timeline) for timeline in timelines])


def hide_in(session, timeline):
    for track in reversed(tracks_of(timeline)):
        if not track.pictures:
            continue
        if track.is_ours() and not track.others:
            session.change(timeline, "SetTrackEnable", VIDEO, track.index, False)
            if bridge.call(timeline, "GetIsTrackEnabled", VIDEO, track.index) is False:
                continue
        # Beside clips of someone, or a track that does not turn off.
        session.change(timeline, "DeleteClips", track.pictures, False)
        if any(picture_of(item) for item in items_in(timeline, VIDEO, track.index)):
            return False
    return True


COMMANDS = {"look_at_review": look, "add_review": add, "remove_review": remove}


def handle(request):
    command = request.get("command")
    if command not in COMMANDS:
        raise bridge.BridgeError(bridge.FAILED, f"unknown command: {command}")
    return COMMANDS[command](bridge.connect(), request)


def main():
    bridge.answer(handle)


if __name__ == "__main__":
    main()

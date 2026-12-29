"""Gives the clips that were made from their proxies the originals of the camera.

The part of the bridge that changes the file of a clip for one with another
content (docs/resolve-bridge.md). A proxy and its original are the same
pictures in another size, so there is more to prove than for a copy: before,
that both have the same frames, and after, that no timeline and nothing that a
person gave to the clip changed. The clip keeps its proxy, linked.
"""

import json
import os
import time

import bridge
import media
import rushes

# The bin where the files are looked at, for as long as that takes.
TAG = "Banc originals"
SOUND = "Audio Ch"
# What a file says of itself. A clip on its original may say what the original
# does, unless a person had chosen something else.
OF_THE_FILE = ("PAR", "Data Level", "Alpha mode", "Input Color Space")
# Of the metadata, what a person types: for when the rest cannot be told from
# that of the file.
TYPED = ("Comments", "Description", "Good Take", "Keywords", "People")
CROPS = ("CropLeft", "CropRight", "CropTop", "CropBottom")
# Resolve's number for "crop", which shows the pixels as they are.
SCALE_CROP = 1
SCALING_RULE = "timelineInputResMismatchBehavior"
SAME_SHAPE = 0.01
# Clips looked at between two comparisons: Resolve reads two files for each.
LARGEST_GROUP = 10


def read(target, name, *args):
    """None for what this version of Resolve does not tell."""
    return rushes.attempt(bridge.call, target, name, *args) if bridge.has(target, name) else None


def nodes_of(item):
    """The nodes of the grade of an item: for each one, its LUT and its tools."""
    graph = read(item, "GetNodeGraph")
    if graph is None:
        return [[None, None]] * int(read(item, "GetNumNodes") or 0)
    count = int(read(graph, "GetNumNodes") or 0)
    names = ("GetLUT", "GetToolsInNode")
    return [[read(graph, name, number) for name in names] for number in range(1, count + 1)]


def look_of(item):
    """The framing and the grade of an item, compared before and after."""
    found = [
        read(item, "GetProperty"),
        nodes_of(item),
        read(item, "GetFusionCompCount"),
        read(item, "GetCurrentVersion"),
    ]
    return json.dumps(found, sort_keys=True, default=str)


def is_graded(item):
    nodes = nodes_of(item)
    return len(nodes) > 1 or any(lut or tools for lut, tools in nodes)


def size_of(clip):
    text = media.text_of(clip, "Resolution").lower().split("x")
    sides = [rushes.number(side) for side in text]
    return sides if len(sides) == 2 and all(sides) else None  # noqa: PLR2004


class Fresh:
    """What Resolve reads in a file nobody touched, None if it does not read it."""

    def __init__(self, clip):
        self.given = bridge.given_to(clip)
        self.metadata = read(clip, "GetMetadata") or {}
        self.size = size_of(clip)
        self.sound = media.text_of(clip, SOUND)


def look_at(session, folder, file, known, clip=None):
    """Imports a file for as long as it takes to look at it.

    Gives what is in it, and whether it has the frames of `clip`. Nothing if
    Resolve does not read it, or gives back a clip of the person instead.
    """
    if not session.change(session.pool, "SetCurrentFolder", folder):
        return None, False
    imported = session.change(session.pool, "ImportMedia", [file]) or []
    if not imported:
        return None, False
    same = clip is None or rushes.is_same_media(clip, imported[0])
    new = [one for one in imported if bridge.need(one, "GetMediaId") not in known]
    found = Fresh(imported[0]) if new or clip is not None else None
    if new:
        session.change(session.pool, "DeleteClips", new)
    return found, same


def is_reshaped(small, large):
    """An open gate of 3:2 is common beside a proxy of 16:9."""
    shapes = [width / height for width, height in (small.size, large.size)]
    return abs(shapes[0] / shapes[1] - 1) > SAME_SHAPE


def shows_pixels(project, timeline, item):
    """A crop, or a picture that is not scaled: another size shows something else."""
    properties = read(item, "GetProperty") or {}
    if any(rushes.number(properties.get(name)) for name in CROPS):
        return True
    scaling = rushes.number(properties.get("Scaling"))
    rules = [read(one, "GetSetting", SCALING_RULE) for one in (timeline, project)]
    shown = str(next((one for one in rules if one), "")).lower()
    return scaling == SCALE_CROP or (not scaling and shown == "centercrop")


def differs(project, items, small, large):
    """Whether the picture or the sound of the timelines may change with the file.

    Resolve scales a picture to the timeline, so that another size shows the
    same. An anamorphic original has other pixels, and its proxy may be
    squeezed or not.
    """
    if not items:
        return False
    sounds = small.sound and large.sound and small.sound != large.sound
    pixels = small.given["properties"]["PAR"] != large.given["properties"]["PAR"]
    if sounds or pixels or (small.size is None) != (large.size is None):
        return True
    if small.size == large.size:
        return False
    return is_reshaped(small, large) or any(shows_pixels(project, *one) for one in items)


class Link(bridge.Change):
    """A clip on its proxy that gets its original."""

    def __init__(self, clip, order, small, large):
        super().__init__(clip, order)
        self.metadata = read(clip, "GetMetadata") or {}
        self.small, self.large = small, large
        # A colleague's system writes the path of the same file another way.
        came_from = order["from"]
        self.home = came_from if os.path.isfile(came_from) else order["proxy"]

    def is_linked(self):
        return self.is_on_original() and self.has_proxy(self.order["proxy"])

    def is_on_original(self):
        return bridge.same_path(bridge.clip_path(self.clip), self.order["original"])

    def go(self):
        if bridge.has(self.clip, "LinkFullResolutionMedia"):
            # Its effects are not documented: they are read, never assumed.
            rushes.attempt(
                bridge.call, self.clip, "LinkFullResolutionMedia", self.order["original"]
            )
        if not self.is_on_original():
            bridge.call(self.clip, "ReplaceClip", self.order["original"])
        if self.is_on_original() and not self.has_proxy(self.order["proxy"]):
            bridge.call(self.clip, "LinkProxyMedia", self.order["proxy"])

    def go_back(self):
        bridge.call(self.clip, "ReplaceClip", self.home)
        if bridge.call(self.clip, "GetClipProperty", "Proxy Media Path"):
            read(self.clip, "UnlinkProxyMedia")

    def keeps(self):
        """What a person gave to the clip is still there."""
        before, after = self.given, bridge.given_to(self.clip)
        named = before["name"] != self.order["from"].replace("\\", "/").rsplit("/", 1)[-1]
        if before["reads"] != after["reads"] or (named and before["name"] != after["name"]):
            return False
        for name, value in before["properties"].items():
            now = after["properties"][name]
            chosen = self.small and value != self.small.given["properties"][name]
            of_the_file = name in OF_THE_FILE and not chosen
            if now != value and not (of_the_file and now == self.large.given["properties"][name]):
                return False
        metadata = read(self.clip, "GetMetadata") or {}
        for name, value in self.metadata.items():
            typed = name in TYPED if self.small is None else value != self.small.metadata.get(name)
            if value and typed and metadata.get(name) != value:
                return False
        return True

    def is_done(self):
        return bool(rushes.attempt(lambda: self.is_linked() and self.keeps()))

    def is_as_before(self):
        def compare():
            has_proxy = bridge.call(self.clip, "GetClipProperty", "Proxy Media Path")
            on_it = bridge.same_path(bridge.clip_path(self.clip), self.home)
            return on_it and not has_proxy and self.keeps()

        return bool(rushes.attempt(compare))


def why_not(clip, order):
    """Why a clip must be left alone, None for one to look at."""
    path = None if clip is None else bridge.clip_path(clip)
    proxy = clip and bridge.call(clip, "GetClipProperty", "Proxy Media Path")
    if path and bridge.same_path(path, order["original"]):
        return "already" if proxy else "changed"
    if path != order["from"]:
        return "changed"
    if proxy or bridge.linked_audio(clip):
        return "attached"
    there = all(os.path.isfile(order[name]) for name in ("original", "proxy"))
    return None if there else "file_missing"


class Bench:
    """The clips of a request, and what is known of them before any change."""

    def __init__(self, session, orders, agreed):
        self.session, self.orders, self.agreed = session, orders, agreed
        pool = bridge.pool_clips(session.project)
        self.known = {bridge.need(clip, "GetMediaId"): clip for clip in pool}
        self.items = {}
        wanted = {order["id"] for order in orders}
        for timeline, _, _, identifier, item in bridge.items_of(session.project, wanted):
            self.items.setdefault(identifier, []).append((timeline, item))
        self.timelines = bridge.Timelines(session.project, wanted, look_of)
        self.folder = rushes.bin_of(session, [TAG])

    def prepare(self, order):
        """An outcome, or the change to make."""
        clip = self.known.get(order["id"])
        why = why_not(clip, order)
        if why is not None:
            return why
        if self.folder is None:
            return "refused"
        look = (self.session, self.folder)
        large, same = look_at(*look, order["original"], self.known, clip)
        if large is None:
            return "unreadable"
        if not same:
            return "different"
        small, _ = look_at(*look, order["proxy"], self.known)
        # Nobody but Banc touched the clip if there is nothing to compare with.
        now = small or Fresh(clip)
        items = self.items.get(order["id"], [])
        if not self.agreed and differs(self.session.project, items, now, large):
            return "doubt"
        return Link(clip, order, small, large)

    def has_grade(self, order):
        return any(rushes.attempt(is_graded, item) for _, item in self.items.get(order["id"], []))

    def link(self, orders, is_open):
        """The outcomes of a group, up to one that stops everything."""
        prepared = [self.prepare(order) for order in orders]
        waiting = [n for n, one in enumerate(prepared) if isinstance(one, Link)]
        changes = [prepared[number] for number in waiting]
        if not changes:
            return prepared
        found = bridge.replace_together(changes, is_open, self.timelines)
        if found is None:
            found = []
            for change in changes:
                found += bridge.replace_together([change], is_open, self.timelines)
                if found[-1] in bridge.STOPS:
                    break
        for number, outcome in zip(waiting, found):
            prepared[number] = "linked" if outcome == "replaced" else outcome
        whole = len(found) == len(waiting)
        return prepared if whole else prepared[: waiting[len(found) - 1] + 1]


def link_originals(resolve, request):
    """Links the original of each clip, and proves that nothing else changed. Saves nothing."""
    session = rushes.Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    if request["quiet"] and len(rushes.selected_clips(session)) > 1:
        # It could not be put back: the person may be about to use them.
        return {"state": "selecting"}

    def is_open():
        try:
            return session.elsewhere() is None
        except bridge.BridgeError as error:
            if error.kind not in (bridge.RENDERING, bridge.DIALOG):
                raise
            return False

    deadline = time.monotonic() + request["seconds"]
    orders = request["clips"]
    files = [order[name] for order in orders for name in ("original", "proxy")]
    # Of a call that was cut.
    rushes.attempt(media.clean, session, TAG, files)
    glance = rushes.Glance(session)
    outcomes, graded, size, bench = [], [], 1, None
    try:
        bench = Bench(session, orders, request["agreed"])
        while len(outcomes) < len(orders):
            if outcomes and (time.monotonic() > deadline or not is_open()):
                break
            group = orders[len(outcomes) : len(outcomes) + size]
            found = bench.link(group, is_open)
            pairs = zip(group, found)
            graded += [one["id"] for one, how in pairs if how == "linked" and bench.has_grade(one)]
            outcomes += found
            if outcomes[-1] in bridge.STOPS:
                break
            size = min(2 * size, LARGEST_GROUP)
    finally:
        if bench and bench.folder and rushes.has_moved(session, bench.folder):
            # The person opened another bin meanwhile.
            glance = rushes.Glance(session)
        rushes.attempt(media.clean, session, TAG, files)
        rushes.attempt(glance.restore, rushes.Place.read(session.pool, "GetCurrentFolder"))
    return {"state": "tried", "outcomes": outcomes, "graded": graded}


COMMANDS = {"link_originals": link_originals}


def handle(request):
    command = request.get("command")
    if command not in COMMANDS:
        raise bridge.BridgeError(bridge.FAILED, f"unknown command: {command}")
    return COMMANDS[command](bridge.connect(), request)


def main():
    bridge.answer(handle)


if __name__ == "__main__":
    main()

"""Puts what the team says of a clip on this clip: a flag for a good take, and its comments.

The part of the bridge that writes again where it wrote before
(docs/resolve-bridge.md). Each order tells what Banc put there itself: any
other flag and any other words are those of a person, and stay.
"""

import time

import bridge
import rushes

# Of a good take. Resolve documents the flags of a clip, not the form of its
# field "Good Take".
FLAG = "Green"
FIELD = "Comments"


def words(text):
    """As one line: what a field gives back is not always what it was given."""
    return " ".join(str(text or "").split())


def is_flagged(clip):
    return FLAG in (bridge.call(clip, "GetFlagList") or [])


def set_flag(session, clip, good, ours):
    """Returns whether the flag is Banc's, and whether all is as it should be."""
    there = is_flagged(clip)
    if good and not there and not ours:
        session.change(clip, "AddFlag", FLAG)
        there = is_flagged(clip)
        return there, there
    if not good and ours:
        if there:
            session.change(clip, "ClearFlags", FLAG)
            there = is_flagged(clip)
        return there, not there
    # A person put it there, or took away the one of Banc.
    return ours, True


def comments_of(clip):
    return words((bridge.call(clip, "GetMetadata") or {}).get(FIELD))


def set_words(session, clip, text, ours):
    """Returns the words that are Banc's, and whether all is as it should be."""
    there = comments_of(clip)
    if there == words(text):
        return text, True
    if there != words(ours):
        return ours, True
    session.change(clip, "SetMetadata", FIELD, text)
    if comments_of(clip) == words(text):
        return text, True
    return ours, False


def place_note(session, clip, order):
    """What became of the note of a clip."""
    if clip is None or bridge.clip_path(clip) != order["path"]:
        return {"state": "changed"}
    needed = ("GetFlagList", "AddFlag", "ClearFlags", "GetMetadata", "SetMetadata")
    if not all(bridge.has(clip, name) for name in needed):
        return {"state": "refused", "flag": order["our_flag"], "text": order["our_text"]}
    flag, flagged = set_flag(session, clip, order["good"], order["our_flag"])
    text, written = set_words(session, clip, order["text"], order["our_text"])
    state = "placed" if flagged and written else "refused"
    return {"state": state, "flag": flag, "text": text}


def place_notes(resolve, request):
    """Clip after clip, until the time is over. Saves nothing."""
    session = rushes.Session(resolve, request)
    elsewhere = session.enter()
    if elsewhere is not None:
        return {"state": elsewhere}
    deadline = time.monotonic() + request["seconds"]
    clips = {bridge.call(clip, "GetMediaId"): clip for clip in bridge.pool_clips(session.project)}
    outcomes = []
    for order in request["clips"]:
        if outcomes and time.monotonic() >= deadline:
            break
        outcomes.append(place_note(session, clips.get(order["id"]), order))
    return {"state": "tried", "outcomes": outcomes}


COMMANDS = {"place_notes": place_notes}


def handle(request):
    command = request.get("command")
    if command not in COMMANDS:
        raise bridge.BridgeError(bridge.FAILED, f"unknown command: {command}")
    return COMMANDS[command](bridge.connect(), request)


def main():
    bridge.answer(handle)


if __name__ == "__main__":
    main()

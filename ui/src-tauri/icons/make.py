"""Draws every icon of Banc: a B made of two clips against a playhead.

Run it from anywhere after a change of the drawing: python3 make.py
It needs Pillow, and writes the files of this folder, the favicon and the
icon of the session helper. The build does not run it.
"""

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TILE, PLAYHEAD, CLIPS = "#191c20", "#f3f4f5", "#f4691f"
OVERSAMPLING = 8
# Heights on a grid of 32: top, end of the first clip, start of the second,
# bottom. Even numbers fall on whole pixels at 16 px.
LARGE = (5, 14, 16, 27)
SMALL = (4, 14, 16, 28)


def draw(size, margin=0.0, mask=False):
    """The icon at one size. `mask` gives the bare shape, in black."""
    side = size * OVERSAMPLING
    image = Image.new("RGBA", (side, side))
    pen = ImageDraw.Draw(image)
    unit = side * (1 - 2 * margin) / 32
    start = side * margin

    def block(left, top, right, bottom, radius, color, corners=(True,) * 4):
        box = [start + left * unit, start + top * unit]
        box += [start + right * unit - 1, start + bottom * unit - 1]
        # Pillow refuses a radius of exactly half the height.
        pen.rounded_rectangle(
            box, max(0, radius * unit - 2), fill=color, corners=corners
        )

    top, first, second, bottom = SMALL if size <= 32 else LARGE
    if not mask:
        block(0, 0, 32, 32, 7, TILE)
    right_side = (False, True, True, False)
    clips = "black" if mask else CLIPS
    block(6, top, 10, bottom, 0.8, "black" if mask else PLAYHEAD)
    block(12, top, 23, first, (first - top) / 2, clips, right_side)
    block(12, second, 26, bottom, (bottom - second) / 2, clips, right_side)
    # Averaged with premultiplied alpha, or the edges turn dark.
    small = image.convert("RGBa").resize((size, size), Image.Resampling.BOX)
    return small.convert("RGBA")


def favicon():
    """The small drawing, as SVG."""
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
  <rect width="32" height="32" rx="7" fill="{TILE}"/>
  <rect x="6" y="4" width="4" height="24" rx=".8" fill="{PLAYHEAD}"/>
  <path d="M12 4h6a5 5 0 0 1 0 10h-6zM12 16h8a6 6 0 0 1 0 12h-8z" fill="{CLIPS}"/>
</svg>
"""


def main():
    names = {"32x32": 32, "128x128": 128, "128x128@2x": 256, "icon": 512}
    for name, size in names.items():
        draw(size).save(HERE / f"{name}.png", optimize=True)

    sizes = [256, 128, 64, 48, 32, 24, 16]
    images = [draw(size) for size in sizes]
    images[0].save(
        HERE / "icon.ico",
        sizes=[(size, size) for size in sizes],
        append_images=images[1:],
    )

    # The icons of macOS leave a margin around their tile.
    sizes = [1024, 512, 256, 128, 64, 32, 16]
    images = [draw(size, 1 / 16 if size <= 32 else 100 / 1024) for size in sizes]
    images[0].save(HERE / "icon.icns", append_images=images[1:])

    public = ROOT / "ui/public"
    (public / "favicon.svg").write_text(favicon(), encoding="utf-8")
    draw(32).save(public / "favicon.png", optimize=True)

    helper = ROOT / "crates/banc-session/icons"
    (helper / "tray-32.rgba").write_bytes(draw(32).tobytes())
    (helper / "tray-mask-32.rgba").write_bytes(draw(32, mask=True).tobytes())


if __name__ == "__main__":
    main()

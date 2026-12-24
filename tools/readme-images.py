# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=11"]
# ///
"""Lays the `render` example's screens out as the pictures in the README and the guides.

    cargo run -p octowhere-ui --example render -- target/renders
    uv run tools/readme-images.py target/renders docs/images

Each screen is cut to the panel's circle on a transparent ground, so the pictures sit on a light
page and a dark one alike. The readings in them are the example's synthetic fixtures.
"""

import sys
from pathlib import Path

from PIL import Image, ImageDraw

PANEL = 466
GAP = 28
BEZEL = 10
BEZEL_COLOUR = (58, 58, 62, 255)
SCALE = 4

SHEETS = {
    "screens.png": (
        5,
        320,
        [
            "clock",
            "compass-heading",
            "members-bearing-circle-four",
            "messages-03-private",
            "startup-frame-97",
        ],
    ),
    "mesh-screens.png": (
        4,
        320,
        [
            "add-code",
            "messages-01-inbox",
            "removal-03-incoming-request",
            "members-crowded",
        ],
    ),
}


def disc(size: int, inset: int) -> Image.Image:
    """An antialiased mask of a circle `inset` px inside a square of `size`."""
    mask = Image.new("L", (size * SCALE, size * SCALE), 0)
    edge = inset * SCALE
    ImageDraw.Draw(mask).ellipse((edge, edge, size * SCALE - edge - 1, size * SCALE - edge - 1), fill=255)
    return mask.resize((size, size), Image.Resampling.LANCZOS)


def device(path: Path, across: int) -> Image.Image:
    """The screen at `path` in a plain bezel, `across` px wide."""
    size = PANEL + 2 * BEZEL
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.paste(BEZEL_COLOUR, (0, 0), disc(size, 0))
    screen = Image.new("RGB", (size, size))
    screen.paste(Image.open(path).convert("RGB"), (BEZEL, BEZEL))
    out.paste(screen, (0, 0), disc(size, BEZEL))
    return out.resize((across, across), Image.Resampling.LANCZOS)


def main() -> None:
    renders, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    for name, (columns, across, screens) in SHEETS.items():
        rows = -(-len(screens) // columns)
        pitch = across + GAP
        sheet = Image.new("RGBA", (columns * pitch - GAP, rows * pitch - GAP), (0, 0, 0, 0))
        for i, screen in enumerate(screens):
            at = (i % columns * pitch, i // columns * pitch)
            sheet.paste(device(renders / f"{screen}.png", across), at)
        sheet.save(out / name)


main()

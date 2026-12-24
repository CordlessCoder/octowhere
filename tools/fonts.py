# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools>=4.60"]
# ///
"""Cuts the fixed fonts in `assets/fonts` from their families' variable fonts.

    git clone --depth 1 --filter=blob:none --sparse https://github.com/google/fonts google-fonts
    git -C google-fonts sparse-checkout set ofl/martianmono ofl/hankengrotesk ofl/saira
    uv run tools/fonts.py google-fonts/ofl assets/fonts

fontdue reads no variation axes, so each weight and width the UI uses is a font of its own, with
all of its family's glyphs. Martian Mono's capitals are 0.8 em tall, and the screens are laid out
for a monospaced face with capitals of 0.7 em and a pen step of 0.6 em, so its em is enlarged and
its width axis set to land on both.
"""

import shutil
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

# The em that makes Martian Mono's 800-unit capitals 0.7 em, and the width whose 686-unit step is
# then 0.6 em.
MONO_EM = 1143
MONO_WIDTH = 96.4

# Each family's directory, its variable font, and the cuts taken from it: the style's name, its
# place on the axes, and its em where it is not the family's own.
FAMILIES = {
    "martianmono": (
        "MartianMono[wdth,wght].ttf",
        "Martian Mono",
        [
            ("Regular", {"wdth": MONO_WIDTH, "wght": 400}, MONO_EM),
            ("Bold", {"wdth": MONO_WIDTH, "wght": 700}, MONO_EM),
            ("ExtraBold", {"wdth": MONO_WIDTH, "wght": 800}, MONO_EM),
        ],
    ),
    "hankengrotesk": ("HankenGrotesk[wght].ttf", "Hanken Grotesk", [("Light", {"wght": 300}, None)]),
    "saira": ("Saira[wdth,wght].ttf", "Saira Expanded", [("SemiBold", {"wdth": 125, "wght": 600}, None)]),
}


def cut(source: Path, family: str, style: str, axes: dict[str, float], em: int | None) -> TTFont:
    """The font at `source` fixed at `axes`, named for the cut, on an em of `em` units."""
    font = instantiateVariableFont(TTFont(source, recalcTimestamp=False), axes)
    if em is not None:
        font["head"].unitsPerEm = em
    names = {1: f"{family} {style}", 2: "Regular", 4: f"{family} {style}", 6: f"{family}-{style}".replace(" ", "")}
    for name, text in names.items():
        font["name"].setName(text, name, 3, 1, 0x409)
    for name in (16, 17, 25):
        font["name"].removeNames(nameID=name)
    return font


def main() -> None:
    families, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    for directory, (variable, family, cuts) in FAMILIES.items():
        for style, axes, em in cuts:
            font = cut(families / directory / variable, family, style, axes, em)
            font.save(out / f"{family.replace(' ', '')}-{style}.ttf")
        shutil.copyfile(families / directory / "OFL.txt", out / f"{family.replace(' ', '')}-OFL.txt")


main()

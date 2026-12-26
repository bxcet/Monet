"""Development tool: builds the subset fonts in assets/fonts from the upstream variable fonts.

Usage: python tools/fonts.py <folder with GoogleSansFlex.ttf, MaterialSymbolsRounded.ttf, MaterialSymbolsRounded.codepoints>
Needs fonttools. Not part of the installed application.
Icon names come from crates/monet-ui/src/icons.rs, so that file is the only list to edit.
"""
import re, sys
from io import BytesIO
from pathlib import Path
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

src = Path(sys.argv[1])
root = Path(__file__).resolve().parent.parent


def build(source, unicodes, features, axes, name):
    options = subset.Options(layout_features=features, notdef_outline=True, hinting=False)
    options.name_IDs = ["*"]
    font = TTFont(src / source)
    s = subset.Subsetter(options)
    s.populate(unicodes=unicodes)
    s.subset(font)
    # Reload: pinning axes on a font object that was just subset still sees the dropped glyphs.
    data = BytesIO()
    font.save(data)
    data.seek(0)
    font = instancer.instantiateVariableFont(TTFont(data), axes)
    path = root / "assets" / "fonts" / name
    font.save(path)
    print(name, path.stat().st_size)


points = dict(line.split() for line in (src / "MaterialSymbolsRounded.codepoints").read_text().splitlines())
rs = (root / "crates/monet-ui/src/icons.rs").read_text()
wanted = {name: code for code, name in re.findall(r"= '\\u\{(\w+)\}', // (\w+)", rs)}
wrong = {n: (c, points.get(n)) for n, c in wanted.items() if points.get(n) != c}
if wrong:
    sys.exit(f"icons.rs disagrees with the font: {wrong}")

build("MaterialSymbolsRounded.ttf", [int(c, 16) for c in wanted.values()], [],
      {"GRAD": 0, "wght": (300, 400, 700)}, "MaterialSymbolsRounded-Monet.ttf")

ranges = [(0x20, 0x24F), (0x2B0, 0x36F), (0x370, 0x52F), (0x1E00, 0x1EFF), (0x2000, 0x22FF)]
build("GoogleSansFlex.ttf", [c for a, b in ranges for c in range(a, b + 1)],
      ["kern", "liga", "calt", "ccmp", "locl", "mark", "mkmk", "tnum"],
      {"wdth": 100, "slnt": 0, "wght": (300, 400, 800)}, "GoogleSansFlex-Monet.ttf")

"""Development tool: draws the icons of the programs in assets/icons from the upstream icon font.

Usage: python tools/window_icons.py <folder with MaterialSymbolsRounded.ttf>
Needs Pillow. Not part of the installed application.
"""
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

FRONT = "white"
APPS = [
    ("monet", "\ue9b0", "#4c6fd8"),
    ("files", "\ue2c7", "#2f7de1"),
    ("settings", "\ue8b8", "#5d6472"),
    ("music", "\ue405", "#c2416b"),
    ("tasks", "\uf190", "#1f8a70"),
    ("snip", "\ue3c2", "#8a52c9"),
]
out = Path(__file__).resolve().parent.parent / "assets" / "icons"
out.mkdir(exist_ok=True)


def draw(glyph, back, size):
    big = size * 8
    font = ImageFont.truetype(str(Path(sys.argv[1]) / "MaterialSymbolsRounded.ttf"), int(big * 0.66))
    axes = {a["name"]: a["default"] for a in font.get_variation_axes()}
    axes[next(n for n in axes if b"ill" in n)] = 1
    font.set_variation_by_axes(list(axes.values()))
    mask = Image.new("L", (big, big))
    ImageDraw.Draw(mask).text((big / 2, big / 2), glyph, 255, font, "mm")
    # The middle of the glyph, not of its line.
    ink = mask.crop(mask.getbbox())
    # Outlines of a variable font overlap, which leaves hairlines.
    ink = ink.filter(ImageFilter.MaxFilter(5)).filter(ImageFilter.MinFilter(5))
    picture = Image.new("RGBA", (big, big))
    ImageDraw.Draw(picture).rounded_rectangle((0, 0, big - 1, big - 1), big * 0.28, back)
    picture.paste(FRONT, ((big - ink.width) // 2, (big - ink.height) // 2), ink)
    return picture.resize((size, size), Image.LANCZOS)


for name, glyph, back in APPS:
    for size in (24, 64):
        draw(glyph, back, size).save(out / f"{name}-{size}.png", optimize=True)
    sizes = [16, 20, 24, 32, 40, 48, 64, 256]
    pictures = [draw(glyph, back, s) for s in sizes]
    pictures[-1].save(out / f"{name}.ico", sizes=[(s, s) for s in sizes], append_images=pictures[:-1])

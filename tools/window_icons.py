"""Development tool: draws the window icons in assets/icons from the upstream icon font.

Usage: python tools/window_icons.py <folder with MaterialSymbolsRounded.ttf>
Needs Pillow. Not part of the installed application.
"""
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

BACK, FRONT = "#4c6fd8", "white"
out = Path(__file__).resolve().parent.parent / "assets" / "icons"
out.mkdir(exist_ok=True)
for name, glyph in [("files", "\ue2c7"), ("monet", "\ue9b0")]:
    for size in (24, 64):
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
        ImageDraw.Draw(picture).rounded_rectangle((0, 0, big - 1, big - 1), big * 0.28, BACK)
        picture.paste(FRONT, ((big - ink.width) // 2, (big - ink.height) // 2), ink)
        picture.resize((size, size), Image.LANCZOS).save(out / f"{name}-{size}.png", optimize=True)

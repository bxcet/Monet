"""Development tool: writes assets/emoji.txt from the data files of Unicode.

Usage: python tools/emoji.py <folder with emoji-test.txt, emoji-data.txt and en.xml>

emoji-test.txt and emoji-data.txt are from unicode.org (version 15.1, the one that Segoe UI Emoji of Windows 11 has), en.xml is
common/annotations/en.xml of CLDR. All of them have the Unicode License v3. Not part of the installed application.

Lines: "#Group", or the emoji, a tab, its name, a tab, more words to find it by. "~" in an emoji is the place of the skin tone,
and "^" one that has U+FE0F without a tone.
"""

import re
import sys
from pathlib import Path
from xml.etree import ElementTree

src = Path(sys.argv[1])
root = Path(__file__).resolve().parent.parent
read = lambda name: (src / name).read_text(encoding="utf-8")

bases = set()
for line in read("emoji-data.txt").splitlines():
    if m := re.match(r"(\w+)(?:\.\.(\w+))?\s*; Emoji_Modifier_Base\b", line):
        bases.update(range(int(m[1], 16), int(m[2] or m[1], 16) + 1))

words = {}
for a in ElementTree.fromstring(read("en.xml")).iter("annotation"):
    if a.get("type") != "tts":
        words[a.get("cp")] = a.text.split(" | ")

groups, qualified = [], set()
for line in read("emoji-test.txt").splitlines():
    if line.startswith("# group: "):
        groups.append((line[9:], []))
    elif m := re.match(r"([0-9A-F ]+?)\s*; fully-qualified\s*# \S+ E[\d.]+ (.+)", line):
        emoji = "".join(chr(int(c, 16)) for c in m[1].split())
        qualified.add(emoji)
        if not re.search("[\U0001F3FB-\U0001F3FF]", emoji):
            groups[-1][1].append((emoji, m[2]))

out = []
for group, all in groups:
    if group == "Component":
        continue
    out.append("#" + group)
    for emoji, name in all:
        place = "".join(c + "~" if ord(c) in bases else c for c in emoji).replace("~\uFE0F", "^")
        toned = place.replace("~", "\U0001F3FF").replace("^", "\U0001F3FF")
        if toned == emoji or toned not in qualified:
            place = emoji
        known = re.split(r"\W+", name.lower())
        extra = [w for w in words.get(emoji.replace("\uFE0F", ""), []) if w.lower() not in known]
        out.append(f"{place}\t{name}\t{' '.join(extra)}")

path = root / "assets" / "emoji.txt"
path.write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")
print(len(out), "lines,", path.stat().st_size, "bytes")

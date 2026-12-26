# 5. Google Sans Flex and Material Symbols, embedded and subset

Date: 2026-12-26. Status: accepted.

## Problem

Material You needs its typeface and icons. The upstream files are 3.9 MB and 15.2 MB.

## Decision

Google Sans Flex is published by Google under the SIL Open Font License without a reserved font name.
Material Symbols Rounded is under Apache 2.0. `tools/fonts.py` reduces both to the needed characters, icons
and axes (677 KB and 142 KB). DirectWrite reads them from the executable without a copy.

"Google Sans" is a trademark. It appears as a font credit only and never in Monet's own name or branding.

## Trade-offs

Python is needed to change the icon set, as a development tool only. Scripts outside Latin, Greek and
Cyrillic use the Windows fallback fonts. Roboto Flex is not included; font choice is on the roadmap.

#!/usr/bin/env python3
"""Extract HarfBuzz's `name` table language maps into Rust for hr-info.

Usage: python scripts/gen-name-languages.py path/to/hb-ot-name-language-static.hh
"""

import re
import sys
from pathlib import Path

source = Path(sys.argv[1]).read_text(encoding="utf-8")
entry = re.compile(r"^\s*\{\s*(0x[0-9a-fA-F]+|\d+),\s*\"([^\"]+)\"\}")

# Keep HarfBuzz's copyright and permission notice.
notice = source[: source.index("*/") + 2]

out = [
    notice,
    "",
    "// Generated from HarfBuzz's hb-ot-name-language-static.hh by",
    "// scripts/gen-name-languages.py.",
    "",
]
for table, name in (("_hb_ms_language_map", "MS_LANGUAGES"), ("_hb_mac_language_map", "MAC_LANGUAGES")):
    section = source.split(f"{table}[] =", 1)[1].split("};", 1)[0]
    entries = []
    for line in section.splitlines():
        m = entry.match(line)
        if m:
            entries.append((int(m.group(1), 0), m.group(2).lower()))
    entries.sort()
    out.append(f"pub(crate) static {name}: &[(u16, &str)] = &[")
    for code, lang in entries:
        out.append(f"    (0x{code:04x}, \"{lang}\"),")
    out.append("];")
    out.append("")
sys.stdout.write("\n".join(out))

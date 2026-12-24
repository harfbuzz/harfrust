"""Build a fixture whose coverage and class tables list a glyph repeatedly.

Run with fontTools installed. The generated font uses the repository's MIT
license. The tables are written by hand, as fontTools merges the repeats.

The n-th glyph of `a` to `h` and of `A` to `H` is covered n times by its own
lookup, by glyph and by range respectively. Coverage index i substitutes the
i-th glyph of `i` to `p`, so shaping shows which of the entries was found. The
n-th glyph of `1` to `8` is kerned by a class table that lists `x` in n ranges,
the i-th of them in class i, which kerns by -10i.
"""

from pathlib import Path
from struct import pack

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables.DefaultTable import DefaultTable


def words(*values):
    return pack(f">{len(values)}h", *values)


def offset_list(header, items):
    """The words of `header`, then the count of, offsets to and data of items."""
    pos = 2 * (len(header) + 1 + len(items))
    offsets = []
    for item in items:
        offsets.append(pos)
        pos += len(item)
    return words(*header, len(items), *offsets) + b"".join(items)


def layout_table(feature, lookup_type, lookups):
    """A table with one feature that applies `lookups`, lists of subtables."""
    scripts = words(1) + b"DFLT" + words(8, 4, 0, 0, -1, 1, 0)
    indices = range(len(lookups))
    features = words(1) + feature + words(8, 0, len(lookups), *indices)
    lookups = offset_list([], [offset_list([lookup_type, 0], l) for l in lookups])
    start = 10
    offsets = (start, start + len(scripts), start + len(scripts) + len(features))
    return words(1, 0, *offsets) + scripts + features + lookups


def single_subst(n, coverage):
    return words(2, 6 + 2 * n, n, *substitutes[:n]) + coverage


def class_kerning(first, n):
    values = words(*(-10 * i for i in range(n + 1)))
    coverage = words(1, 1, first)
    class1 = words(1, first, 1, 0)
    ranges = (word for i in range(n) for word in (second, second, i + 1))
    class2 = words(2, n, *ranges)
    pos = 16 + len(values)
    offsets = (pos, pos + len(coverage), pos + len(coverage) + len(class1))
    header = words(2, offsets[0], 4, 0, *offsets[1:], 1, n + 1)
    return header + values + coverage + class1 + class2


names = [".notdef", *"abcdefghABCDEFGHijklmnop12345678x"]
gid = names.index
substitutes = [gid(name) for name in "ijklmnop"]
second = gid("x")

builder = FontBuilder(1000, isTTF=True)
builder.setupGlyphOrder(names)
builder.setupCharacterMap({ord(name): name for name in names[1:]})
builder.setupGlyf({name: TTGlyphPen(None).glyph() for name in names})
builder.setupHorizontalMetrics({name: (500, 0) for name in names})
builder.setupHorizontalHeader(ascent=800, descent=-200)
font = builder.font

lookups = []
for n, name in enumerate("abcdefgh", 1):
    lookups.append([single_subst(n, words(1, n, *[gid(name)] * n))])
for n, name in enumerate("ABCDEFGH", 1):
    ranges = (word for i in range(n) for word in (gid(name), gid(name), i))
    lookups.append([single_subst(n, words(2, n, *ranges))])
font["GSUB"] = DefaultTable("GSUB")
font["GSUB"].data = layout_table(b"ccmp", 1, lookups)
subtables = [class_kerning(gid(name), n) for n, name in enumerate("12345678", 1)]
font["GPOS"] = DefaultTable("GPOS")
font["GPOS"].data = layout_table(b"kern", 2, [subtables])

font["head"].created = font["head"].modified = 3400000000
font.recalcTimestamp = False
font.save(Path(__file__).with_name("layout-duplicates.ttf"))

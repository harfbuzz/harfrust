"""Build a PairPosFormat1 fixture whose pair sets list a second glyph repeatedly.

Run with fontTools installed. The generated font uses the repository's MIT
license. The pair sets of `a` to `h` list `x` one to eight times, each time with
another advance, so shaping shows which of the records was found. Those of `A`
to `H` do the same with a placement added, which makes them a second subtable
that isn't plain kerning.
"""

from pathlib import Path

from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen


first = "abcdefgh"
second = "ijklmnop"
names = [".notdef", *first, *first.upper(), *second, "x"]
builder = FontBuilder(1000, isTTF=True)
builder.setupGlyphOrder(names)
builder.setupCharacterMap({ord(name): name for name in names[1:]})
builder.setupGlyf({name: TTGlyphPen(None).glyph() for name in names})
builder.setupHorizontalMetrics({name: (500, 0) for name in names})
builder.setupHorizontalHeader(ascent=800, descent=-200)
font = builder.font
pairs = "\n".join(
    f"pos {a} {b} {-10 * (j + 1)}; pos {a.upper()} {b} <1 0 {-10 * (j + 1)} 0>;"
    for i, a in enumerate(first)
    for j, b in enumerate(second[: i + 1])
)
addOpenTypeFeaturesFromString(font, f"feature kern {{ {pairs} }} kern;")
# Feature syntax can't repeat a pair, so make all the second glyphs `x` here.
for subtable in font["GPOS"].table.LookupList.Lookup[0].SubTable:
    for pair_set in subtable.PairSet:
        for record in pair_set.PairValueRecord:
            record.SecondGlyph = "x"
font["head"].created = font["head"].modified = 3400000000
font.recalcTimestamp = False
font.save(Path(__file__).with_name("pairpos1-duplicates.ttf"))

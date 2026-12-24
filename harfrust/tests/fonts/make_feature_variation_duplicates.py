"""Build a fixture whose feature variations substitute a feature repeatedly.

Run with fontTools installed. The generated font uses the repository's MIT
license. Its `calt` feature is replaced three times under a condition that
always holds, by features that substitute `b`, `c` and `d` for `a`, so shaping
shows which of the records was found.
"""

from pathlib import Path

from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables import otTables


names = [".notdef", *"abcd"]
builder = FontBuilder(1000, isTTF=True)
builder.setupGlyphOrder(names)
builder.setupCharacterMap({ord(name): name for name in names[1:]})
builder.setupGlyf({name: TTGlyphPen(None).glyph() for name in names})
builder.setupHorizontalMetrics({name: (500, 0) for name in names})
builder.setupHorizontalHeader(ascent=800, descent=-200)
font = builder.font
addOpenTypeFeaturesFromString(
    font,
    """
    lookup B { sub a by b; } B;
    lookup C { sub a by c; } C;
    lookup D { sub a by d; } D;
    feature calt { lookup B; lookup C; lookup D; } calt;
    """,
)

substitutions = []
for lookup in range(3):
    record = otTables.FeatureTableSubstitutionRecord()
    record.FeatureIndex = 0
    record.Feature = otTables.Feature()
    record.Feature.FeatureParams = None
    record.Feature.LookupListIndex = [lookup]
    record.Feature.LookupCount = 1
    substitutions.append(record)
variation = otTables.FeatureVariationRecord()
variation.ConditionSet = otTables.ConditionSet()
variation.ConditionSet.ConditionTable = []
variation.ConditionSet.ConditionCount = 0
variation.FeatureTableSubstitution = otTables.FeatureTableSubstitution()
variation.FeatureTableSubstitution.Version = 0x00010000
variation.FeatureTableSubstitution.SubstitutionRecord = substitutions
variation.FeatureTableSubstitution.SubstitutionCount = len(substitutions)
gsub = font["GSUB"].table
gsub.Version = 0x00010001
gsub.FeatureVariations = otTables.FeatureVariations()
gsub.FeatureVariations.Version = 0x00010000
gsub.FeatureVariations.FeatureVariationRecord = [variation]
gsub.FeatureVariations.FeatureVariationCount = 1

font["head"].created = font["head"].modified = 3400000000
font.recalcTimestamp = False
font.save(Path(__file__).with_name("feature-variation-duplicates.ttf"))

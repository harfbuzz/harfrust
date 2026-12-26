# hr-info

Command-line font information utility for the HarfRust library, equivalent to
HarfBuzz's `hb-info`.

## Installation

```bash
cargo install hr-info
```

## Usage

```bash
hr-info [OPTIONS] <font-file>
```

With no query option, `hr-info` prints the short information (`--show-all`):
names, technology, Unicode and glyph counts, units per em and line extents.
`-a/--all` prints everything, and `-q/--quiet` drops labels and headers for
machine-readable output.

```bash
hr-info font.ttf                           # short information
hr-info -a font.ttf                        # everything
hr-info --list-tables font.ttf             # table tags and sizes
hr-info --list-features --script=Arab font.ttf
hr-info --get-name=13 --get-metric=xhgt font.ttf
hr-info --list-variations font.ttf
hr-info --show-extents --variations=wght=700 font.ttf
hr-info --get-table=cmap font.ttf > cmap.bin
```

Metric and baseline values the font does not state are synthesized, as in
`hb-info`, and marked with `*`.

### Query options

- `--show-face-count`, `--show-family`, `--show-subfamily`,
  `--show-unique-name`, `--show-full-name`, `--show-postscript-name`,
  `--show-version`, `--show-technology`, `--show-unicode-count`,
  `--show-glyph-count`, `--show-upem`, `--show-extents`
- `--get-name`, `--get-style`, `--get-metric`, `--get-baseline`,
  `--get-meta` (each repeatable), `--get-table`
- `--list-names`, `--list-style`, `--list-metrics`, `--list-baselines`,
  `--list-tables`, `--list-unicodes`, `--list-glyphs`, `--list-scripts`,
  `--list-features`, `--list-variations`, `--list-palettes`, `--list-meta`

`--direction`, `--script`, `--language`, `--ot-script` and `--ot-language`
select the extents, baselines and features reported. `--face-index`,
`--font-size`, `--font-ptem`, `--variations` and `--named-instance` select the
font instance.

## Differences from hb-info

- `--font-bold`, `--font-grade`, `--font-slant`, `--font-ppem`, `--sub-font`
  and `--ft-load-flags` are not supported, `--font-size` takes only integers,
  and the font cannot be read from standard input.
- Palettes are listed without color swatches.
- `.dfont` files are not supported.
- Glyph names are cut at 63 bytes.
- `hr-info` reads fonts with read-fonts, which accepts some tables HarfBuzz's
  sanitizer rejects.
- CFF glyph extents honor the `FontMatrix`, which HarfBuzz ignores. This shows
  only in synthesized baselines that measure a glyph.

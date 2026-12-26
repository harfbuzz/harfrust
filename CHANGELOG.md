# Change Log

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](http://keepachangelog.com/)
and this project adheres to [Semantic Versioning](http://semver.org/).

## [Unreleased]

### Added

- Add `hr-info`, a port of HarfBuzz's `hb-info` that reports a font's names,
  metrics, baselines, style, tables, character and glyph sets, layout scripts
  and features, variations, color palettes and `meta` entries.
- Add `Script::from_ot_tag`, which converts an OpenType script tag to a
  Unicode script, as `hb_ot_tag_to_script` does.
- Make `Direction::is_horizontal` and `Direction::is_vertical` public.

## [0.16.2] - 2026-11-26

This release tracks HarfBuzz 15.2.0 and requires Rust 1.85 or later.

### Added

- Add an experimental WebAssembly shaper for fonts with a `Wasm` table.
  Enable the `wasm` Cargo feature and select `Shaper::Wasm` through
  `ShapeOptions::shapers` to use it. OpenType remains the default.
  `hr-shape` supports `--list-shapers` and `--shapers=wasm,ot`.
- Add `Buffer::glyph_infos_raw` and `Buffer::glyph_positions_raw`, raw views
  of a buffer's items and positions. Calling them again leaves an earlier
  pointer valid; borrowing the items or reallocating the buffer, which
  `Buffer::reserve` can do, may not.
- Add `Buffer::has_positions`, which says whether a buffer has glyph
  positions without borrowing them.

### Changed

- Speed up shaping with multiple ranged features on monotone clusters and
  tracing callbacks that only read the message text.
- Color-glyph paint callbacks that recurse into another glyph must guard
  against cycles and limit their own recursion depth, as in HarfBuzz.

### Fixed

- Match HarfBuzz in four shaping fixes made after 15.2.0: give the USE generic
  bases U+2015, U+2022 and U+25FB..U+25FE their class; apply vertical `kern`
  and `kerx` values in the advance direction, and apply vertical state-machine
  kerning at all; put the dotted circle after a reph written as Ra + Halant in
  a broken Indic cluster; and fail the buffer when an AAT state machine that
  does not advance spends the work budget.
- Charge only non-advancing AAT state transitions against that budget, so
  long runs that make progress can finish shaping.
- Honor variation selectors in C glyph lookups, including legacy Arabic
  mappings for default variation sequences. Match HarfBuzz when synthesizing
  missing glyph origins, converting glyph names, and computing fallback
  baselines for OpenType script tags.
- Fix the lifetime of C glyph-array pointers across repeated getter calls,
  and handle reentrant destroy callbacks when replacing callbacks or
  destroying objects. Paged getters now clear the output count when called
  without an array.
- Include the Unicode data license in the published `harfrust` crate.

## [0.16.1] - 2026-11-19

This release matches HarfBuzz 15.2.0,
and has an MSRV (minimum supported Rust version) of 1.85.

### Added

- Add `Buffer::set_not_found_glyph` and `Buffer::not_found_glyph`, and
  `hr-shape --not-found-glyph`, to select a replacement for characters not
  found in the font, matching HarfBuzz.
- Add `Buffer::push_utf16` and `Buffer::push_latin1` for bulk input with a
  caller-supplied cluster offset.
- Accept separate horizontal and vertical scales in `hr-shape --font-size`,
  matching HarfBuzz.

### Changed

- Reduce setup overhead for short ASCII runs and bulk C API text input.
- Speed up OpenType contextual matching and AAT kerning and subtable filtering.
- Reuse C API font instances for cached shaping plans whose layout does not
  depend on variation coordinates, and inline the C glyph-flags accessor.

### Fixed

- Match HarfBuzz's Arabic stretch-tile placement, repeat limits and legacy
  fallback mappings; correct Indic initial matra detection, Hangul dotted-circle
  properties, Khmer coeng reordering, and USE symbol clusters and ZWNJ word
  boundaries.
- Recompose marks introduced by decomposition and keep default ignorables from
  bypassing vowel constraints.
- Honor OpenType and AAT feature-request precedence and fallback-positioning
  selections. Apply eligible `kerx` fallback alongside GPOS, while leaving
  unsupported contour-point attachments untouched.
- Correct AAT vertical tracking, duplicate tracking entries and cross-stream
  kerning, GPOS mark-base searches, and fallback mark placement. Preserve
  unsafe-to-break flags for nonmonotone clusters and positioning dependencies.
- Scale fractional glyph extents before rounding, including cursive anchors,
  and preserve CBDT painting order.
- Stop valid complex fonts, such as Duployan ones, from exhausting the shaping
  work budget: skipped glyphs are charged 1/32 of an operation, and the
  per-character work and length allowances are larger, matching HarfBuzz.
- Round scaled glyph extents outward on both axes, also when a negative scale
  reverses an axis, matching HarfBuzz. The vertical bearing was rounded inward
  before.

## [0.16.0] - 2026-11-11

This release matches HarfBuzz [v15.1.0](https://github.com/harfbuzz/harfbuzz/releases/tag/15.1.0),
and has an MSRV (minimum supported Rust version) of 1.85.

### Breaking changes

- Update `read-fonts` to 0.47. `Font` and the rest of the font model that
  HarfRust re-exports come from that release.

### Added

- Extend the C subsetting API with reusable plans, glyph mappings, configurable
  table passthrough, user data, and C++ ownership helpers.
- Include Unicode 18 additions in the Indic shaping categories.

### Changed

- Bound shaping work across OpenType lookups, contextual matching, cluster
  merging, syllable scanning and AAT processing. Bound AAT cache construction,
  feature-map compilation, and C API layout collection and rendering work.
- Cache glyph-name lookups, C API font tables and outline collections; reuse
  scaled fonts for built-in queries. Improve C API set iteration, language
  interning and shape-plan matching, and decode UTF-16 input in one pass.
- Reduce code size by sharing subtable construction and outlining AAT
  state-machine action handlers.
- Update `icu_properties` to 2.3 and the C API's optional Fontations
  dependencies to Skrifa 0.50, Skera 0.10 and `write-fonts` 0.56.

### Fixed

- Legacy `kern` class lookup no longer truncates glyph IDs above `u16::MAX`.
  An ID that does not fit in 16 bits is out of bounds, matching HarfBuzz and
  `morx`. (#595)
- Indic `rphf`, `pref`, `blwf`, `pstf` and `vatu` detection uses zero-context
  matching for new-spec scripts and allows context for old-spec scripts and
  Malayalam, as HarfBuzz does. It was the other way round.
- Match HarfBuzz's OpenType rounding, including negative halfway values for
  variation deltas, baselines, fallback origins and paint metrics.
- Handle signed AAT state offsets, `kerx` processing direction, format 1
  history and list terminators; reject overflowing attachment chains and
  out-of-range `aalt` selectors.
- Keep syllable cuts consistent across shaping passes, bound Indic base
  searches to their syllable, initialize Hangul feature state, and rewind
  the buffer before reading a dotted circle's source.
- Propagate GPOS mark offsets using running advance totals and reverse
  cursive chains iteratively. Reject overflowing cursive attachments and
  GSUB extension subtables with a conflicting direction.
- Keep C API callback data and table blobs alive while in use, run destroy
  callbacks before releasing owned resources, and honor object immutability
  during callbacks and destruction. Leave buffers reusable after a shaping
  panic and avoid writing to the shared empty buffer.

## [0.15.0] - 2026-10-21

This release matches HarfBuzz [v15.0.0](https://github.com/harfbuzz/harfbuzz/releases/tag/15.0.0),
and has an MSRV (minimum supported Rust version) of 1.85.

### Breaking changes

- Update `read-fonts` to 0.46. `Font` and the rest of the font model that
  HarfRust re-exports come from that release.
- `ShapePlanKey::new` borrows the font for the lifetime of the key. A plan
  built for a font with lookup variations matches only keys at the same
  location.

### Added

- Shape fonts with more than 65,535 glyphs, as specified by ISO/IEC
  14496-22:2026: GSUB and GPOS 1.2, GDEF 1.4, the 24-bit coverage and class
  definition formats, and the extended format of every lookup subtable.
- Apply FeatureVariations 1.1 lookup variations.
- Select feature variations at the default location, whose zero coordinates
  can satisfy a condition.
- Add opt-in `tracing` support with `Buffer::set_message_function` callbacks
  and `hr-shape --trace` output, including intermediate Unicode and glyph
  contents. Tracing also works without `std` and compiles out when disabled.
- Extend the C API with subsetting backed by Skera (the `subset` feature),
  glyph drawing and painting backed by Skrifa (`draw` and `paint`), HarfBuzz
  C++ ownership helpers, MATH and baseline queries, the set and map APIs,
  OpenType tag conversion, glyph collection for sets and lookups, face
  metadata and table enumeration, UTF-16 and Latin-1 buffer input, and batched
  nominal glyph callbacks.

### Changed

- Parse each lookup once per font and keep it, with the font's GSUB, GPOS,
  GDEF and AAT tables, alongside the font data. Creating a `ShaperFont` reads
  no tables.
- Keep parsed `morx`, `mort`, `kern` and `kerx` subtables with the font's
  tables, and build each AAT table's cache when it is first applied. AAT
  shaping is 5 to 13% faster.
- Bound the preprocessing of a font's lookups by work and memory budgets that
  scale with the size of its layout tables and are shared by GSUB, GPOS and
  GDEF. Long contextual coverage arrays are read on demand.
- Reduce code size by replacing the standard library sorts with small heap
  and insertion sorts, sharing AAT class-set collection, and returning `Option`
  from buffer lookups instead of panicking.

### Fixed

- Reject GSUB/GPOS lookups with an out-of-range `lookupType` instead of
  truncating it to `u8`. A malformed font could have e.g. type 3586 dispatched
  as MultipleSubst, expanding a single character into thousands of glyphs and
  costing up to a second per `shape` call. HarfBuzz rejects such tables.
- When a variation selector is replaced by the not-found variation selector glyph, reset that selector's Unicode properties instead of the first glyph's, matching HarfBuzz.
- Document that glyph IDs are not limited to `u16`: glyphs supplied by the caller, such as the not-found variation selector glyph, are passed through unchanged. Shaping tests now cover values above `u16::MAX`.
- Clamp built-in advances that variations take below zero, as HarfBuzz does.
  Custom font callbacks keep signed results.
- At the character cluster level, scan the whole range for its minimum cluster
  when setting unsafe flags.
- Process singleton clusters when producing safe-to-insert-tatweel flags.
- Merge monotone clusters before moving a Hangul tone mark ahead of its
  syllable.
- Round synthesized vertical origins down when a glyph is taller than the line
  by an odd number of units.
- Reorder Telugu length marks before virama and include USE symbol clusters
  in syllable reordering, matching HarfBuzz.
- Reject U+11A7 as a trailing Jamo when composing Hangul.
- Keep every above-base mark when moving a Thai Nikhahit.
- Skip single positioning format 2 for a coverage index past the value
  records, instead of reading past them.

## [0.14.0] - 2026-10-03

This release matches HarfBuzz [v14.5.1](https://github.com/harfbuzz/harfbuzz/releases/tag/14.5.1),
and has an MSRV (minimum supported Rust version) of 1.85.

### Breaking changes

- Replace `UnicodeBuffer` and `GlyphBuffer` with one `Buffer` that holds input
  Unicode code points before shaping and glyphs afterward. `ContentType`
  reports which state the buffer is in. The old buffer types and their
  conversion methods have been removed.
- Replace the `FontRef` entry point with `Font` from `read-fonts`, re-exported
  as `harfrust::Font`. Create a `ShaperFont` from a `Font` (or one of its
  instances) before shaping.
- Replace the old `Shaper`, `ShaperBuilder`, `ShaperInstance`, and `ShaperData`
  API with `ShaperFont`.
- Configure scale and custom `FontFuncs` on `ShaperFont` instead of
  `ShapeOptions`.
- Shape in place with `harfrust::shape(&shaper_font, &mut buffer, options)`.
  It returns `Result<(), ShapeError>` for invalid shaping state or properties,
  rather than returning a separate glyph buffer. Check
  `Buffer::allocation_successful()` separately for allocation or shaping-limit
  failure.

### Migration

Replace `UnicodeBuffer` construction and the returned `GlyphBuffer` with a
single mutable `Buffer`. For example, with `font_data` containing font bytes:

```rust
use harfrust::{shape, Buffer, Font, ShapeOptions, ShaperFont};

let font = Font::new(font_data, 0).expect("invalid font");
let shaper_font = ShaperFont::new(&font);
let mut buffer = Buffer::new();
buffer.push_str("Hello");
buffer.guess_segment_properties();
shape(&shaper_font, &mut buffer, ShapeOptions::new()).expect("shaping failed");
let glyphs = buffer.glyph_infos();
let positions = buffer.glyph_positions();
```

Use `buffer.clear()` to reuse its allocation for another run, then push new
text. Call `guess_segment_properties()` or set the direction and other segment
properties explicitly before shaping.

Use `ShaperFont::set_scale` or `set_scale_separate` for scaling, and
`ShaperFont::set_font_funcs` for custom font callbacks. `ShaperFont` borrows the
`Font` and any supplied callbacks, so it is intended as a short-lived shaping
view; keep the `Font` and callbacks alive and construct a `ShaperFont` as needed.
`ShapeOptions` holds per-call features, an optional plan, and point size.

### Other changes

- Update `read-fonts` to 0.45.0 and use its current font model API.
- Update the built-in Unicode data to 18.0. Add Jurchen, Proto-Cuneiform, and
  Seal script constants to the Rust and C APIs and route them through USE.
- Treat U+180F as default ignorable during shaping.
- Support hexadecimal OpenType language and script overrides in `x-hbot-`
  and `x-hbsc-` private-use subtags, such as `x-hbot-4d4f4e54` for `MONT`.
- Expose Unicode composition, one-step canonical decomposition, and canonical
  combining classes through the public `harfrust::unicode` module.
  Decomposition returns a `Decomposed` enum.
- Add the `harfrust_capi` crate, a C API mirroring the shaping half of
  HarfBuzz's API with an `hr_` prefix in place of `hb_`.
- Speed up repeated `hr-shape` runs and contextual lookup matching.
- Reduce OpenType subtable cache memory by boxing the two large contextual
  cache variants.
- Leave a GPOS mark unattached when it is more than 32767 glyphs from its base,
  as HarfBuzz does, instead of storing a truncated `attach_chain` that
  mispositioned the mark.
- Fix `would_apply` for format 3 (coverage-based) contextual lookups, which
  never matched, so the Indic shaper missed features built from them. Noto Sans
  Bengali's ra-phala (e.g. গ্র) came out as consonant, visible hasant and ra.

## [0.13.3] - 2026-08-25

This release matches HarfBuzz [v14.3.1](https://github.com/harfbuzz/harfbuzz/releases/tag/14.3.1),
and has an MSRV (minimum supported Rust version) of 1.85.

- Add support for shaping legacy AAT `mort` tables, including
  language-specific morph features (#451, #453).
- Handle tuple kerning in AAT `kerx` tables (#452).
- Fix a debug assertion for legacy `kern` state tables that declare more than
  256 classes (#455).
- Synthesize Arabic fallback GSUB lookups, including legacy Windows-1256
  glyph layouts and `no_std` builds (#454, #456).
- Update `read-fonts` to 0.43.3.

## [0.13.2] - 2026-08-23

This release matches HarfBuzz [v14.3.1](https://github.com/harfbuzz/harfbuzz/releases/tag/14.3.1),
and has an MSRV (minimum supported Rust version) of 1.85.

- Speed up contextual and chained-context lookup matching by probing raw rule
  offsets and reusing parsed coverage tables (#437).
- Skip the redundant per-subtable digest test for single-subtable lookups
  (#438).
- Set up glyph-set acceleration before applying legacy `kern` tables (#439).
- Precompute and pack AAT state-machine safe-to-break probes in the face cache
  (#445).
- Cache reusable shaping table metadata and avoid moving shaper and buffer
  temporaries on every shape (#446, #447).

## [0.13.1] - 2026-08-21

This release matches HarfBuzz [v14.3.1](https://github.com/harfbuzz/harfbuzz/releases/tag/14.3.1),
and has an MSRV (minimum supported Rust version) of 1.85.

- Saturate shaping and positioning math across GPOS, kerx, trak, fallback,
  shaping, metrics, and font scaling paths to avoid overflow and better match
  HarfBuzz behavior (#420).
- Cache GDEF mark filtering sets in bitmaps (#421).
- Lock `icu_properties` to 2.2.0 (#422).
- Optimize hot loops in contextual and layout matching by probing rules before
  parsing, hoisting invariants, moving recursion state instead of cloning, and
  replacing per-element copies with block copies (#423, #424, #425).
- Optimize buffer internals by copying small counts inline and charging
  `move_to` operations against `max_ops` (#426, #429).
- Improve AAT shaping performance by walking `morx` subtables through packed
  descriptors, resolving subtable kinds from cached parts, and adding a
  state-machine fast path (#428, #430, #431).
- Skip the post-`morx` digest update when GPOS is not present (#433).
- Add a batched nominal-glyph callback to `FontFuncs` (#434).
- Update `read-fonts` to 0.43.2 (#432, #435).

## [0.13.0] - 2026-08-12

This release matches HarfBuzz [v14.3.1](https://github.com/harfbuzz/harfbuzz/releases/tag/14.3.1),
and has an MSRV (minimum supported Rust version) of 1.85.

- Guard GPOS cursive attachment against out-of-bounds `attach_chain` offsets
  that could panic on buffers longer than 32767 glyphs (#411).
- Apply `calt` to non-Hangul characters in Hangul runs while continuing to
  suppress it for Jamo.
- Preserve the correct component assignments when MultipleSubst output is
  ligated and positioned with mark attachment lookups.
- Apply cross-direction mark attachment offsets immediately.
- Bound syllables to 64 glyphs during shaping.
- Map the collective ISO 15924 `Hrkt` script to the OpenType `kana` script tag.
- Update `read-fonts` to 0.43.0 (#418).

## [0.12.0] - 2026-07-03

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Update `read-fonts` to 0.41.0 (#403).
- Saturate AAT kerning position accumulation to avoid overflow (#400).
- Regenerate the Unicode data tables with the latest `packtab` (#401).
- Keep GPOS variation-index deltas fractional to match HarfBuzz, avoiding
  sub-font-unit advance and placement differences on variable fonts (#403).
- Keep AAT `trak` tracking fractional to match HarfBuzz (#404).

## [0.11.0] - 2026-06-29

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Parse contextual lookup rules in a single pass in the apply path for improved performance (#383).
- Fix integer overflow in fallback positioning shaper (#395).
- Fix overflow panic in skipping_iterator_t when shaping extremely long lines (#397).
- Fix custom nominal glyph cmap caching (#399).

## [0.10.0] - 2026-06-20

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Add support for the new `read-fonts` Font API behind the `experimental_font_api`
  feature flag in both `read-fonts` and `harfrust`, and update `read-fonts` to 0.40.2.
- Reject recursive extension lookups.
- Bound ligature cache construction.

## [0.9.0] - 2026-06-15

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Fix GPOS attachment offset overflow #384
- Require read-fonts 0.40.

## [0.8.4] - 2026-06-02

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Use bytes instead of str storage for language tag table.

## [0.8.3] - 2026-06-01

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Add method for appending bulk glyph infos to UnicodeBuffer.

## [0.8.2] - 2026-05-31

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Allow setting pre- and post-context from codepoints.
- Added `Language::new` constructor that accepts strings or bytes.
- Re-export `GlyphId` so that `FontFuncs` implementors don't need to add extra dependencies
  to name the type.
- Reify glyph flags into a `GlyphFlags` type. Existing methods on `GlyphInfo` remain for now
  to avoid a breaking change but will be removed in a future version.
- Fix AAT in place glyph deletion.

## [0.8.1] - 2026-05-28

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Added support for font function overrides to enable injection of hinted metrics and control
  over character mapping. See `FontFuncs` and `ShapeOptions::font_funcs`.
- Added internal scaling support. See `ShapeOptions::scale` and `ShapeOptions::scale_separate`.

## [0.8.0] - 2026-05-26

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Refactor ot shape context functions into methods.
- Added `ShapeOptions` type as argument to shape calls, preparation for being
  able to pass font functions. `ShapeOptions` accepts shape plan, point size, features.
  `shape_with_plan()` function removed in favor of new builder-style API.
- Document release process to avoid missing LICENSE files.

Release 0.7.1 was released prematurely and yanked from crates.io.

## [0.7.1] - 2026-05-26

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Document release process to avoid missing LICENSE files.

## [0.7.0] - 2026-05-21

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Make core_maths dependency optional and add new libm feature to control it. One of libm or std
  features is now required to build harfrust, matching the behavior of the fontations crates.
  This is a breaking change.

## [0.6.2] - 2026-05-21

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Do not hardcode requirement on libm for read-fonts dependency. Libm is required for read-fonts
  only in nostd environments.

## [0.6.1] - 2026-05-21

This release matches HarfBuzz [v14.2.0](https://github.com/harfbuzz/harfbuzz/releases/tag/14.2.0),
and has an MSRV (minimum supported Rust version) of 1.85.

- Blocklist broken fonts in GDEF. This ports feature from HarfBuzz that was missing before.
- Add LICENSE file symlink to each crate.


## [0.6.0] - 2026-04-09

This release matches HarfBuzz [v14.1.0][harfbuzz-14.1.0], and has an MSRV (minimum supported Rust version) of 1.85.

Roll to `read-fonts` 0.39.0.

## [0.5.2] - 2026-03-04

This release matches HarfBuzz [v13.0.0][harfbuzz-13.0.0], and has an MSRV (minimum supported Rust version) of 1.85.

Fix `hr-shape` dependency, so we can publish on crates.io.

## [0.5.1] - 2026-03-04

This release matches HarfBuzz [v13.0.0][harfbuzz-13.0.0], and has an MSRV (minimum supported Rust version) of 1.85.

- New command-line tool `hr-shape` that is a limited counterpart to HarfBuzz `hb-shape`, in its own `hr-shape` crate.
- As a result of the above, source directory turned into a workspace, with new `harfrust` and `hr-shape` directories.
- Fix bug regarding cluster-level=3.
- Various small performance improvements.
- We stand by the people of Iran.

## [0.5.0] - 2026-01-07

This release matches HarfBuzz [v12.3.0][harfbuzz-12.3.0], and has an MSRV (minimum supported Rust version) of 1.85.

- Update to read-fonts 0.37.0 (and bump MSRV to 1.85).
- Various performance improvements.

## [0.4.1] - 2025-12-08

This release matches HarfBuzz [v12.2.0][harfbuzz-12.2.0], and has an MSRV (minimum supported Rust version) of 1.82.

- Make Script::from_iso15924_tag const.
- Avoid panic when saving syllable indices.

## [0.4.0] - 2025-11-10

This release matches HarfBuzz [v12.2.0][harfbuzz-12.2.0], and has an MSRV (minimum supported Rust version) of 1.82.

- Enable more HarfBuzz tests.
- Fix bug from [HarfBust puzzle](https://github.com/harfbuzz/harfbuzz/issues/5535).
- Update to read-fonts 0.36.0.

## [0.3.2] - 2025-10-15

This release matches HarfBuzz [v12.1.0][harfbuzz-12.1.0], and has an MSRV (minimum supported Rust version) of 1.82.

- Fix "would apply" logic for chained sequence context format 3. This bug was preventing accurate classification of
  characters in Indic syllables for some fonts.
- Various optimizations.

## [0.3.1] - 2025-09-12

This release matches HarfBuzz [v11.5.0][harfbuzz-11.5.0], and has an MSRV (minimum supported Rust version) of 1.82.

- Actually bump MSRV from 1.80 to 1.82.

## [0.3.0] - 2025-09-12

This release matches HarfBuzz [v11.5.0][harfbuzz-11.5.0], and has an MSRV (minimum supported Rust version) of 1.82.

- Update to read-fonts 0.35.0.
- Bump MSRV from 1.80 to 1.82.

## [0.2.1] - 2025-09-12

This release matches HarfBuzz [v11.5.0][harfbuzz-11.5.0], and has an MSRV (minimum supported Rust version) of 1.80.

- Update to Unicode 17.0.
- Fix panic when processing chained sequence context format 3.
- Add accessors for script, language and direction to `ShapePlan`.
- Various optimizations.

## [0.2.0] - 2025-08-29

This release matches HarfBuzz [v11.4.4][harfbuzz-11.4.4], and has an MSRV (minimum supported Rust version) of 1.80.

- Major optimizations to speed up AAT shaping.

## [0.1.2] - 2025-08-20

This release matches HarfBuzz [v11.3.3][harfbuzz-11.3.3], and has an MSRV (minimum supported Rust version) of 1.80.

- Major optimizations to speed up shaping.
- Initial support for shape plan caching in the form of `ShapePlanKey`.

## [0.1.1] - 2025-08-11

This release matches HarfBuzz [v11.3.3][harfbuzz-11.3.3], and has an MSRV (minimum supported Rust version) of 1.75.

- Major optimizations to speed up shaping.

## [0.1.0] - 2025-06-10

This release matches HarfBuzz [v11.2.1][harfbuzz-11.2.1], and has an MSRV (minimum supported Rust version) of 1.75.

- Initial Release of HarfRuzz.

HarfRust is a fork of RustyBuzz.
See [their changelog](https://github.com/harfbuzz/rustybuzz/blob/main/CHANGELOG.md) for details of prior releases.

[Unreleased]: https://github.com/harfbuzz/harfrust/compare/0.16.2...HEAD
[0.16.2]: https://github.com/harfbuzz/harfrust/compare/0.16.1...0.16.2
[0.16.1]: https://github.com/harfbuzz/harfrust/compare/0.16.0...0.16.1
[0.16.0]: https://github.com/harfbuzz/harfrust/compare/0.15.0...0.16.0
[0.15.0]: https://github.com/harfbuzz/harfrust/compare/0.14.0...0.15.0
[0.14.0]: https://github.com/harfbuzz/harfrust/compare/0.13.3...0.14.0
[0.13.3]: https://github.com/harfbuzz/harfrust/compare/0.13.2...0.13.3
[0.13.2]: https://github.com/harfbuzz/harfrust/compare/0.13.1...0.13.2
[0.13.1]: https://github.com/harfbuzz/harfrust/compare/0.13.0...0.13.1
[0.13.0]: https://github.com/harfbuzz/harfrust/compare/0.12.0...0.13.0
[0.12.0]: https://github.com/harfbuzz/harfrust/compare/0.11.0...0.12.0
[0.11.0]: https://github.com/harfbuzz/harfrust/compare/0.10.0...0.11.0
[0.10.0]: https://github.com/harfbuzz/harfrust/compare/0.9.0...0.10.0
[0.9.0]: https://github.com/harfbuzz/harfrust/compare/0.8.4...0.9.0
[0.8.4]: https://github.com/harfbuzz/harfrust/compare/0.8.3...0.8.4
[0.8.3]: https://github.com/harfbuzz/harfrust/compare/0.8.2...0.8.3
[0.8.2]: https://github.com/harfbuzz/harfrust/compare/0.8.1...0.8.2
[0.8.1]: https://github.com/harfbuzz/harfrust/compare/0.8.0...0.8.1
[0.8.0]: https://github.com/harfbuzz/harfrust/compare/0.7.1...0.8.0
[0.7.1]: https://github.com/harfbuzz/harfrust/compare/0.7.0...0.7.1
[0.7.0]: https://github.com/harfbuzz/harfrust/compare/0.6.2...0.7.0
[0.6.2]: https://github.com/harfbuzz/harfrust/compare/0.6.1...0.6.2
[0.6.1]: https://github.com/harfbuzz/harfrust/compare/0.6.0...0.6.1
[0.6.0]: https://github.com/harfbuzz/harfrust/compare/0.5.2...0.6.0
[0.5.2]: https://github.com/harfbuzz/harfrust/compare/0.5.1...0.5.2
[0.5.1]: https://github.com/harfbuzz/harfrust/compare/0.5.0...0.5.1
[0.5.0]: https://github.com/harfbuzz/harfrust/compare/0.4.1...0.5.0
[0.4.1]: https://github.com/harfbuzz/harfrust/compare/0.4.0...0.4.1
[0.4.0]: https://github.com/harfbuzz/harfrust/compare/0.3.2...0.4.0
[0.3.2]: https://github.com/harfbuzz/harfrust/compare/0.3.1...0.3.2
[0.3.1]: https://github.com/harfbuzz/harfrust/compare/0.3.0...0.3.1
[0.3.0]: https://github.com/harfbuzz/harfrust/compare/0.2.1...0.3.0
[0.2.1]: https://github.com/harfbuzz/harfrust/compare/0.2.0...0.2.1
[0.2.0]: https://github.com/harfbuzz/harfrust/compare/0.1.2...0.2.0
[0.1.2]: https://github.com/harfbuzz/harfrust/compare/0.1.1...0.1.2
[0.1.1]: https://github.com/harfbuzz/harfrust/compare/0.1.0...0.1.1
<!-- The last release of RustyBuzz before 0.1.0. -->
[0.1.0]: https://github.com/harfbuzz/harfrust/compare/8c52723ff75e91a33ae36e527baed871097e64bf...0.1.0

[harfbuzz-11.2.1]: https://github.com/harfbuzz/harfbuzz/releases/tag/11.2.1
[harfbuzz-11.3.3]: https://github.com/harfbuzz/harfbuzz/releases/tag/11.3.3
[harfbuzz-11.4.4]: https://github.com/harfbuzz/harfbuzz/releases/tag/11.4.4
[harfbuzz-11.5.0]: https://github.com/harfbuzz/harfbuzz/releases/tag/11.5.0
[harfbuzz-12.1.0]: https://github.com/harfbuzz/harfbuzz/releases/tag/12.1.0
[harfbuzz-12.2.0]: https://github.com/harfbuzz/harfbuzz/releases/tag/12.2.0
[harfbuzz-12.3.0]: https://github.com/harfbuzz/harfbuzz/releases/tag/12.3.0
[harfbuzz-13.0.0]: https://github.com/harfbuzz/harfbuzz/releases/tag/13.0.0
[harfbuzz-14.1.0]: https://github.com/harfbuzz/harfbuzz/releases/tag/14.1.0

[@khaledhosny]: https://github.com/khaledhosny

[#65]: https://github.com/harfbuzz/harfrust/pull/65

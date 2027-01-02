use std::{fs, path::PathBuf};

use harfrust::{font::Font, shape, Buffer, Direction, ShapeOptions, ShaperFont};

fn font_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fonts")
        .join("text-rendering-tests")
        .join(name)
}

#[test]
fn feature_ranges_follow_clusters_and_caller_order() {
    let font_data =
        include_bytes!("../fonts/in-house/8f0b8947e8c9bc0c11ac95d91654bd1b769e494a.ttf");
    let font = Font::new(font_data.as_slice(), 0).unwrap();
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);
    let features = [
        "salt[4:]=2",
        "-salt[2:8]",
        "salt[0:3]",
        "-salt[8:8]",
        "-salt[12:2]",
    ]
    .map(|s| s.parse().unwrap());

    for clusters in [
        [0, 2, 4, 6, 8, 10, 12, u32::MAX],
        [u32::MAX, 12, 10, 8, 6, 4, 2, 0],
        [0, 2, 8, 6, 4, 10, 12, u32::MAX],
        [8; 8],
    ] {
        let mut buffer = Buffer::new();
        for cluster in clusters {
            for _ in 0..12 {
                buffer.push(u32::from('a'), cluster);
            }
        }
        buffer.guess_segment_properties();
        shape(
            &shaper,
            &mut buffer,
            ShapeOptions::new().features(&features),
        )
        .unwrap();
        assert_eq!(buffer.len(), 96);
        for (i, info) in buffer.glyph_infos().iter().enumerate() {
            let expected = match clusters[i / 12] {
                0..=2 => 8,            // a.one
                3..=7 | u32::MAX => 7, // a
                _ => 9,                // a.two
            };
            assert_eq!(info.glyph_id, expected);
        }
    }
}

#[test]
fn hangul_tone_reordering_preserves_monotone_character_clusters() {
    assert_eq!(
        crate::shape(
            "tests/fonts/text-rendering-tests/FDArrayTest257.otf",
            "\u{AC00}\u{302E}",
            "--cluster-level=1 --show-flags --no-glyph-names",
        ),
        "[47=0+1000|1=0+1000]"
    );
}

// This test uses `TestGPOSThree.ttf`, which has a GPOS table.
// It verifies that GPOS attachment offset propagation scales safely without integer overflow
// for extremely long grapheme clusters (as fixed in commit 6bccd74).
#[test]
fn issue_384_overly_long_grapheme_cluster_gpos_does_not_overflow() {
    let font_data = fs::read(font_path("TestGPOSThree.ttf")).expect("failed to read test font");
    let font = Font::new(font_data, 0).expect("failed to parse test font");
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);
    let shaping_font = shaper;

    let mut text = String::with_capacity(35_002);
    text.push('e');
    text.extend(std::iter::repeat_n('\u{0301}', 35_000));
    text.push('X');

    let mut buffer = Buffer::new();
    buffer.push_str(&text);
    buffer.guess_segment_properties();

    shape(&shaping_font, &mut buffer, ShapeOptions::new()).unwrap();
}

// Uses `Calculator-Regular.ttf` (no GPOS table) to verify fallback mark positioning.
// A large scale factor amplifies mark heights, triggering fallback integer overflows
// with a lower grapheme count of 5,000.
#[test]
fn issue_384_overly_long_grapheme_cluster_fallback_does_not_overflow() {
    let font_data =
        fs::read(font_path("Calculator-Regular.ttf")).expect("failed to read test font");
    let font = Font::new(font_data, 0).expect("failed to parse test font");
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);
    let mut shaping_font = shaper;

    let mut text = String::with_capacity(5002);
    text.push('e');
    text.extend(std::iter::repeat_n('\u{0301}', 5000));
    text.push('X');

    let mut buffer = Buffer::new();
    buffer.push_str(&text);
    buffer.guess_segment_properties();

    shaping_font.set_scale(10_000_000);
    shape(&shaping_font, &mut buffer, ShapeOptions::new()).unwrap();
}

// The glyph is 2143 units tall in a 2048-unit line. Its synthesized origin
// halves -95 toward negative infinity, matching HarfBuzz.
#[test]
fn synthesized_vertical_origin_floors_negative_half_height() {
    assert_eq!(
        crate::shape(
            "tests/fonts/text-rendering-tests/Calculator-Regular.ttf",
            "\u{03AE}",
            "--direction=ttb --no-glyph-names",
        ),
        "[825=0@-628,-1603+0,-2048]"
    );
}

#[test]
fn shaping_long_line_kern_does_not_overflow_glyph_data() {
    let font_data = fs::read(font_path("TestKERNOne.otf")).expect("failed to read test font");
    let font = Font::new(font_data, 0).expect("failed to parse test font");
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);
    let shaping_font = shaper;

    let mut text = String::with_capacity(70_000);
    for _ in 0..35_000 {
        text.push('u');
        text.push('T');
    }

    let mut buffer = Buffer::new();
    buffer.push_str(&text);
    buffer.guess_segment_properties();

    shape(&shaping_font, &mut buffer, ShapeOptions::new()).unwrap();
}

/// A mark more than `i16::MAX` glyphs after its base cannot store that
/// distance in its attachment chain. HarfBuzz leaves such a mark unattached
/// instead of storing a truncated chain.
#[test]
fn mark_too_far_from_its_base_is_left_unattached() {
    let mut text = String::from("x");
    text.extend(std::iter::repeat_n('\u{0301}', 32_769));
    let output = crate::shape(
        "tests/fonts/rb_custom/BungeeTint-Regular.ttf",
        &text,
        "--features=-mkmk --no-glyph-names --no-clusters",
    );
    let glyphs: Vec<&str> = output.trim_matches(['[', ']']).split('|').collect();
    assert_eq!(glyphs.len(), 32_770);
    assert_eq!(glyphs[32_768], "975@-369,0+0");
    assert_eq!(glyphs[32_769], "975+0");
}

// Sorting these marks temporarily puts the minimum cluster inside the run.
// It must remain exempt from flags applied to the other clusters.
#[test]
fn reordered_character_clusters_keep_the_minimum_boundary_safe() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/BungeeTint-Regular.ttf",
            "\u{030B}\u{0323}\u{031B}",
            "--cluster-level=2 --show-flags --no-glyph-names",
        ),
        "[986=2+0#1|987=1+0#1|984=0+0]"
    );
}

/// A zero-valued PairPosFormat1 record is still a concat hazard. In the test
/// font, changing `X` to `V` selects another record and changes `A`'s advance.
#[test]
fn pair_pos_format1_zero_record_is_unsafe_to_concat() {
    assert_eq!(
        crate::shape(
            "tests/fonts/pairpos1-zero-record.otf",
            "BAXB",
            "--features=test --no-glyph-names --no-positions --no-clusters \
             --show-flags --unsafe-to-concat",
        ),
        "[66|65#2|88#2|66]"
    );
}

/// A pair set should list each second glyph once. If one is listed again, the
/// order of the binary search decides which of its records applies.
/// In the test font, `a` to `h` list `x` one to eight times, the n-th time with
/// an advance of -10n, as kerning; `A` to `H` do the same with a placement.
/// The expected records are the ones HarfBuzz finds.
#[test]
fn pair_pos_format1_repeated_second_glyph_matches_harfbuzz() {
    let shape = |text| {
        crate::shape(
            "tests/fonts/pairpos1-duplicates.ttf",
            text,
            "--no-glyph-names --no-clusters",
        )
    };
    assert_eq!(shape("axbxcxdxexfxgxhx"), "[1+490|25+500|2+490|25+500|3+480|25+500|4+480|25+500|5+470|25+500|6+470|25+500|7+460|25+500|8+460|25+500]");
    assert_eq!(shape("AxBxCxDxExFxGxHx"), "[9@1,0+490|25+500|10@1,0+490|25+500|11@1,0+480|25+500|12@1,0+480|25+500|13@1,0+470|25+500|14@1,0+470|25+500|15@1,0+460|25+500|16@1,0+460|25+500]");
}

/// Like the above, for coverage tables that list a glyph again and class tables
/// that put it in several ranges.
/// In the test font, the n-th glyph of `a` to `h` is covered n times by glyph,
/// and of `A` to `H` n times by range, each time with another substitute. The
/// n-th digit is kerned by a class table with n ranges for `x`, the i-th of
/// which kerns by -10i.
/// The expected entries are the ones HarfBuzz finds.
#[test]
fn repeated_coverage_and_class_glyphs_match_harfbuzz() {
    let shape = |text| {
        crate::shape(
            "tests/fonts/layout-duplicates.ttf",
            text,
            "--no-glyph-names --no-clusters",
        )
    };
    assert_eq!(
        shape("abcdefgh"),
        "[17+500|17+500|18+500|18+500|19+500|19+500|20+500|20+500]"
    );
    assert_eq!(
        shape("ABCDEFGH"),
        "[17+500|17+500|18+500|18+500|19+500|19+500|20+500|20+500]"
    );
    assert_eq!(shape("1x2x3x4x5x6x7x8x"), "[25+490|33+500|26+490|33+500|27+480|33+500|28+480|33+500|29+470|33+500|30+470|33+500|31+460|33+500|32+460|33+500]");
}

/// If feature variations substitute a feature repeatedly, the first record
/// applies, as in HarfBuzz, which reads them in order.
/// In the test font, the records substitute `b`, `c` and `d` for `a`.
#[test]
fn repeated_feature_substitution_matches_harfbuzz() {
    assert_eq!(
        crate::shape(
            "tests/fonts/feature-variation-duplicates.ttf",
            "a",
            "--no-glyph-names --no-clusters",
        ),
        "[2+500]"
    );
}

/// A ligature set that cannot possibly match reports an unsafe-to-concat
/// hazard, whichever path reaches that conclusion.
///
/// `LigatureSet::apply` has two of them: a walk over the ligatures, and a fast
/// path that first asks a digest whether any ligature takes this second glyph
/// at all. The walk reports a hazard when a multi-component ligature wants a
/// different second glyph; the digest was returning without reporting one, so
/// the same font and the same text gave different flags depending on which
/// path ran. These two fonts are where that showed.
///
/// HarfBuzz 14.1.0 -- and its main branch, which has not touched these files
/// since -- reports no hazard here. Its own two paths disagree the same way,
/// and the walk is the one that looks right, so this follows the walk.
#[test]
fn ligature_digest_reports_the_same_concat_hazard_as_the_walk() {
    for font in [
        "tests/fonts/aots/gsub4_1_multiple_ligatures_f1.otf",
        "tests/fonts/aots/gsub4_1_multiple_ligatures_f2.otf",
    ] {
        assert_eq!(
            crate::shape(
                font,
                "\u{0012}\u{0015}",
                "--features=test --no-clusters --no-glyph-names --ned \
                 --show-flags --unsafe-to-concat",
            ),
            "[18#2|21@1500,0#2]",
            "{font}"
        );
    }
}

// With 'pref' requested, the unformed pref candidate after KA is the VIRAMA,
// and skipping halants from there runs off the end of the syllable. Final
// reordering must stop searching for a base rather than read past the syllable,
// which flagged the buffer as failed and dropped the reph's 'abvm' attachment.
#[test]
fn indic_pref_candidate_at_end_of_syllable_ends_base_search() {
    assert_eq!(
        crate::shape(
            "tests/fonts/in-house/55e2910dbc9ef5dd89f4e146e7e0152169545b6a.ttf",
            "\u{0D4E}\u{0D15}\u{0020}\u{0D15}\u{0D4D}",
            "--features=pref",
        ),
        "[kamlym=0+1038|rephmlym=0@-363,0+0|space=2+309|kamlym=3+1038|viramamlym=3+0]"
    );
}

// Nikhahit moves ahead of every above-base mark before SARA AM, keeping each
// mark rather than repeating the first.
#[test]
fn thai_sara_am_after_two_above_base_marks() {
    assert_eq!(
        crate::shape(
            "tests/fonts/in-house/63a539a90a371ccf028dc2dcced9b63b07163be7.ttf",
            "\u{0E01}\u{0E48}\u{0E49}\u{0E33}",
            "",
        ),
        "[uni0E01=0+500|uni0E4D=0+0|uni0E48=0+0|uni0E49=0+0|uni0E32=0+500]"
    );
}

/// A `morx` language-tag feature entry names an `ltag` record by index. The
/// record is read directly rather than by walking every earlier record: a font
/// with thousands of aliased 64 KB strings and thousands of entries made that
/// walk cost seconds per shape plan. The test font's `ltag` holds `fr`, `en`
/// and `zh-Hant`; four entries select records 1 to 4 (the last is out of range)
/// and each substitutes `a` with a different glyph.
#[cfg(feature = "aat")]
#[test]
fn morx_language_tag_selects_ltag_record_by_index() {
    for (language, expected) in [
        ("", "[gid1=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=fr", "[gid4=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=en", "[gid5=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=en-US", "[gid5=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=EN_us", "[gid5=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=e", "[gid1=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=eng", "[gid1=0+600|gid2=1+600|gid3=2+600]"),
        (
            "--language=zh-Hant-TW",
            "[gid6=0+600|gid2=1+600|gid3=2+600]",
        ),
        ("--language=zh", "[gid1=0+600|gid2=1+600|gid3=2+600]"),
        ("--language=de", "[gid1=0+600|gid2=1+600|gid3=2+600]"),
    ] {
        assert_eq!(
            crate::shape("tests/fonts/morx-language-tag.ttf", "abc", language),
            expected,
            "{language}"
        );
    }
}

#[test]
fn tatweel_flag_production_cleans_singleton_cluster_flags() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/BungeeTint-Regular.ttf",
            "\u{0302}\u{0300}",
            "--cluster-level=2 --safe-to-insert-tatweel --show-flags --no-glyph-names",
        ),
        "[976=0+0|974=1@0,249+0#1]"
    );
}

#[test]
fn singleton_tatweel_opportunity_is_unsafe_to_break() {
    assert_eq!(
        crate::shape(
            "tests/fonts/in-house/73c3222a2992bac9067663888d2a1503774976bb.ttf",
            "\u{0628}\u{0628}",
            "--safe-to-insert-tatweel --show-flags --no-glyph-names",
        ),
        "[5=1+200#5|1=0+200]"
    );
}

/// A part of the text shaped with the rest as context takes the same forms
/// as in the whole text, also when shaping reverses the buffer because its
/// direction differs from the script's native direction.
#[test]
fn context_is_reversed_with_the_buffer() {
    let font_data =
        include_bytes!("../fonts/in-house/65984dfce552a785f564422aadf4715fa07795ad.ttf");
    let font = Font::new(font_data.as_slice(), 0).unwrap();
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);

    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let glyphs = |pre_context: &str, text: &str, post_context: &str| {
            let mut buffer = Buffer::new();
            buffer.push_str(text);
            buffer.set_pre_context(pre_context);
            buffer.set_post_context(post_context);
            buffer.set_direction(direction);
            buffer.guess_segment_properties();
            shape(&shaper, &mut buffer, ShapeOptions::new()).unwrap();

            let pre_context: Vec<u32> = pre_context.chars().rev().map(u32::from).collect();
            let post_context: Vec<u32> = post_context.chars().map(u32::from).collect();
            assert_eq!(buffer.pre_context_codepoints(), pre_context);
            assert_eq!(buffer.post_context_codepoints(), post_context);

            let mut infos = buffer.glyph_infos().to_vec();
            infos.sort_by_key(|info| info.cluster);
            infos.iter().map(|info| info.glyph_id).collect::<Vec<_>>()
        };

        for joiner in ["", "\u{200D}"] {
            let whole = glyphs("", &format!("\u{0628}{joiner}\u{0627}"), "");
            assert_eq!(
                glyphs("", "\u{0628}", &format!("{joiner}\u{0627}")),
                whole[..1],
                "{direction:?} {joiner:?}"
            );
            assert_eq!(
                glyphs(&format!("\u{0628}{joiner}"), "\u{0627}", ""),
                whole[1..],
                "{direction:?} {joiner:?}"
            );
        }
    }
}

// https://github.com/harfbuzz/harfbuzz/issues/6536
#[cfg(feature = "aat")]
#[test]
fn kerx_format1_list_end() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-list-end.ttf", "aab", ""),
        "[a=0@50,0+611|a=1@40,0+601|b=2@31,0+646]"
    );
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/kerx-list-end.ttf",
            "aab",
            "--show-flags --unsafe-to-concat"
        ),
        "[a=0@50,0+611#2|a=1@40,0+601#3|b=2@31,0+646#3]"
    );
}

// https://github.com/harfbuzz/harfbuzz/issues/6536
#[cfg(feature = "aat")]
#[test]
fn kerx_format1_negative_list() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-negative-list.ttf", "aab", ""),
        "[a=0@-50,0+511|a=1@-40,0+521|b=2@-31,0+584]"
    );
}

// https://github.com/harfbuzz/harfbuzz/issues/6536
#[cfg(feature = "aat")]
#[test]
fn kerx_format1_value_index() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-value-index.ttf", "ab", ""),
        "[a=0+561|b=1@30,0+645]"
    );
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-value-index.ttf", "cb", ""),
        "[c=0+480|b=1@70,0+685]"
    );
}

// https://github.com/harfbuzz/harfbuzz/issues/6536
#[cfg(feature = "aat")]
#[test]
fn kerx_format1_short_list() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-short-list.ttf", "aab", ""),
        "[a=0+561|a=1+561|b=2@31,0+646]"
    );
}

// https://github.com/harfbuzz/harfbuzz/issues/6536
#[cfg(feature = "aat")]
#[test]
fn kerx_format1_retained_stack() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-retained-stack.ttf", "aab", ""),
        "[a=0@42,0+603|a=1@17,0+578|b=2@44,0+659]"
    );
}

// The format 4 subtable runs backwards, attaching each fatha to its base.
// Disable format 1 kerning so this regression isolates attachment direction.
#[cfg(feature = "aat")]
#[test]
fn kerx_process_direction_arabic_marks() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/kerx-backwards-arabic.ttf",
            "\u{0648}\u{064E}\u{0644}\u{064E}\u{062F}",
            "--features=-kern",
        ),
        "[uni062F.fina=4+474|uni064E=2@-10,-28+0|uni0644.init=2+212|uni064E=0@157,-211+0|uni0648=0+468]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_process_direction_ltr_marks() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-backwards-mark.ttf", "xb", ""),
        "[m=0@325,600+150|b=1+615]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_process_direction_ltr_kerning() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-backwards-kern.ttf", "ba", ""),
        "[b=0@30,0+645|a=1+561]"
    );
}

/// Builds a font from `tables`, which must be sorted by tag.
fn sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut data = 0x0001_0000u32.to_be_bytes().to_vec();
    data.extend((tables.len() as u16).to_be_bytes());
    data.extend([0; 6]);
    let mut offset = 12 + 16 * tables.len();
    for (tag, table) in tables {
        data.extend(*tag);
        data.extend(0u32.to_be_bytes());
        data.extend((offset as u32).to_be_bytes());
        data.extend((table.len() as u32).to_be_bytes());
        offset += table.len().next_multiple_of(4);
    }
    for (_, table) in tables {
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    data
}

// A Devanagari font whose `ccmp` feature turns KA (glyph 2) into 257 copies
// of itself. Glyph 1 is VOWEL SIGN I and glyph 3 is DOTTED CIRCLE.
fn ka_expanding_font() -> Vec<u8> {
    // cmap: one format 12 subtable mapping U+093F, U+0915 and U+25CC.
    let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12];
    cmap.extend([0, 12, 0, 0, 0, 0, 0, 52, 0, 0, 0, 0, 0, 0, 0, 3]);
    for (ch, glyph) in [(0x0915u32, 2u32), (0x093F, 1), (0x25CC, 3)] {
        cmap.extend(ch.to_be_bytes());
        cmap.extend(ch.to_be_bytes());
        cmap.extend(glyph.to_be_bytes());
    }

    // GSUB: script `dev2` -> feature `ccmp` -> one MultipleSubst lookup.
    #[rustfmt::skip]
    let mut gsub = vec![
        0, 1, 0, 0, 0, 10, 0, 30, 0, 44, // header
        0, 1, b'd', b'e', b'v', b'2', 0, 8, // one script
        0, 4, 0, 0, // default LangSys only
        0, 0, 0xFF, 0xFF, 0, 1, 0, 0, // required feature none, feature 0
        0, 1, b'c', b'c', b'm', b'p', 0, 8, // one feature
        0, 0, 0, 1, 0, 0, // lookup 0
        0, 1, 0, 4, // one lookup
        0, 2, 0, 0, 0, 1, 0, 8, // multiple substitution, one subtable
        0, 1, 0, 8, 0, 1, 0, 14, // format 1, coverage, one sequence
        0, 1, 0, 1, 0, 2, // coverage format 1: glyph 2
        2, 1, // sequence: 513 glyphs
    ];
    gsub.extend([0, 2].repeat(513));

    sfnt(&[
        (b"GSUB", gsub),
        (b"cmap", cmap),
        (b"maxp", vec![0, 0, 0x50, 0, 0, 4]),
    ])
}

// Inserting a dotted circle into a buffer that `ccmp` has already grown to
// its glyph limit must give up rather than spin on the glyph that no longer
// fits in the output.
#[test]
fn dotted_circle_insertion_stops_when_the_buffer_is_full() {
    let font = Font::new(ka_expanding_font(), 0).expect("failed to parse test font");
    let instance = font.instance_builder().build();
    let shaping_font = ShaperFont::new(&instance);

    // 512 characters allow 262144 glyphs; `ccmp` produces 1 + 511 * 513 of
    // them, leaving no room for the dotted circle the orphan vowel needs.
    let mut text = String::from("\u{093F}");
    text.extend(std::iter::repeat_n('\u{0915}', 511));

    let mut buffer = Buffer::new();
    buffer.push_str(&text);
    buffer.guess_segment_properties();
    shape(&shaping_font, &mut buffer, ShapeOptions::new()).unwrap();
    assert!(!buffer.allocation_successful());

    // One consonant fewer leaves room, and the dotted circle goes in.
    let mut buffer = Buffer::new();
    buffer.push_str(&text[..text.len() - '\u{0915}'.len_utf8()]);
    buffer.guess_segment_properties();
    shape(&shaping_font, &mut buffer, ShapeOptions::new()).unwrap();
    assert!(buffer.allocation_successful());
    assert_eq!(buffer.len(), 1 + 510 * 513 + 1);
    assert_eq!(buffer.glyph_infos()[1].glyph_id, 3);
}

// Native CoreText reference positions were measured on macOS 15.8.2 and 26.6.2.
// Unlike Apple's written pop/reset rules, CoreText retains eight circular
// history slots, initially referring to the first glyph, and ignores Reset.
// Each action list walks the history independently, wrapping every eight values.
// See https://github.com/harfbuzz/harfbuzz/pull/6540.
#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_leftover() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-stack-leftover.ttf", "abc", ""),
        "[a=0+561|b=1@30,0+645|c=2+480]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_extra_value() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-stack-extra-value.ttf", "ab", ""),
        "[a=0@60,0+621|b=1@10,0+625]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_double_push() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-stack-double-push.ttf", "ab", ""),
        "[a=0@30,0+591|b=1+615]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_zero_first() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-stack-zero-first.ttf", "ab", ""),
        "[a=0@30,0+591|b=1+615]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_zero_middle() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/kerx-stack-zero-middle.ttf",
            "abc",
            ""
        ),
        "[a=0@30,0+591|b=1+615|c=2@10,0+490]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_negative_odd() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/kerx-stack-negative-odd.ttf",
            "aab",
            ""
        ),
        "[a=0@-50,0+511|a=1@-40,0+521|b=2@-31,0+584]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stack_arabic_shape() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/kerx-stack-arabic-shape.ttf",
            "abcd",
            ""
        ),
        "[a=0@50,0+611|b=1+615|c=2@20,0+500|d=3+615]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_stream_20() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-stream-20.ttf", "abababababababababab", ""),
        "[a=0@10,0+571|b=1@10,0+625|a=2@10,0+571|b=3@10,0+625|a=4@10,0+571|b=5@10,0+625|a=6@10,0+571|b=7@10,0+625|a=8@10,0+571|b=9@10,0+625|a=10@10,0+571|b=11@10,0+625|a=12@10,0+571|b=13@10,0+625|a=14@10,0+571|b=15@10,0+625|a=16@10,0+571|b=17@10,0+625|a=18@10,0+571|b=19@10,0+625]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_reset_before_action() {
    assert_eq!(
        crate::shape(
            "tests/fonts/rb_custom/kerx-reset-before-action.ttf",
            "ab",
            ""
        ),
        "[a=0@30,0+591|b=1+615]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_reset_and_push() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-reset-and-push.ttf", "ab", ""),
        "[a=0@20,0+581|b=1@10,0+625]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_long_list_64() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-long-list-64.ttf", "a", ""),
        "[a=0@64,0+625]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_history_20() {
    assert_eq!(
        crate::shape("tests/fonts/rb_custom/kerx-history-20.ttf", "abababababababababab", ""),
        "[a=0@10,0+571|b=1@10,0+625|a=2@10,0+571|b=3@10,0+625|a=4@10,0+571|b=5@10,0+625|a=6@10,0+571|b=7@10,0+625|a=8@10,0+571|b=9@10,0+625|a=10@10,0+571|b=11@10,0+625|a=12@34,0+595|b=13@32,0+647|a=14@30,0+591|b=15@49,0+664|a=16@46,0+607|b=17@43,0+658|a=18@40,0+601|b=19@37,0+652]"
    );
}

#[cfg(feature = "aat")]
#[test]
fn kerx_coretext_history_wrap_and_reset() {
    let cases = [
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "a", "[a=0@241,0+802]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "ab", "[a=0@214,0+775|b=1@37,0+652]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "aba", "[a=0@184,0+745|b=1@40,0+655|a=2@37,0+598]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "abababa", "[a=0@56,0+617|b=1@30,0+645|a=2@49,0+610|b=3@46,0+661|a=4@43,0+604|b=5@40,0+655|a=6@37,0+598]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "abababab", "[a=0@34,0+595|b=1@32,0+647|a=2@30,0+591|b=3@49,0+664|a=4@46,0+607|b=5@43,0+658|a=6@40,0+601|b=7@37,0+652]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "ababababa", "[a=0@10,0+571|b=1@34,0+649|a=2@32,0+593|b=3@30,0+645|a=4@49,0+610|b=5@46,0+661|a=6@43,0+604|b=7@40,0+655|a=8@37,0+598]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "abababababababab", "[a=0@10,0+571|b=1@10,0+625|a=2@10,0+571|b=3@10,0+625|a=4@10,0+571|b=5@10,0+625|a=6@10,0+571|b=7@10,0+625|a=8@34,0+595|b=9@32,0+647|a=10@30,0+591|b=11@49,0+664|a=12@46,0+607|b=13@43,0+658|a=14@40,0+601|b=15@37,0+652]"),
        ("tests/fonts/rb_custom/kerx-history-20.ttf", "ababababababababa", "[a=0@10,0+571|b=1@10,0+625|a=2@10,0+571|b=3@10,0+625|a=4@10,0+571|b=5@10,0+625|a=6@10,0+571|b=7@10,0+625|a=8@10,0+571|b=9@34,0+649|a=10@32,0+593|b=11@30,0+645|a=12@49,0+610|b=13@46,0+661|a=14@43,0+604|b=15@40,0+655|a=16@37,0+598]"),
        ("tests/fonts/rb_custom/kerx-long-list-64.ttf", "ba", "[b=0@56,0+671|a=1@8,0+569]"),
        ("tests/fonts/rb_custom/kerx-long-list-64.ttf", "bba", "[b=0@56,0+671|b=1+615|a=2@8,0+569]"),
        ("tests/fonts/rb_custom/kerx-long-list-64.ttf", "aaa", "[a=0@168,0+729|a=1@16,0+577|a=2@8,0+569]"),
        ("tests/fonts/rb_custom/kerx-reset-and-push.ttf", "abab", "[a=0@20,0+581|b=1@10,0+625|a=2@20,0+581|b=3@10,0+625]"),
        ("tests/fonts/rb_custom/kerx-reset-and-push.ttf", "b", "[b=0@30,0+645]"),
        ("tests/fonts/rb_custom/kerx-reset-and-push.ttf", "abb", "[a=0@20,0+581|b=1@30,0+645|b=2@10,0+625]"),
        ("tests/fonts/rb_custom/kerx-reset-and-push.ttf", "abaaba", "[a=0@20,0+581|b=1@10,0+625|a=2+561|a=3@20,0+581|b=4@10,0+625|a=5+561]"),
        ("tests/fonts/rb_custom/kerx-reset-before-action.ttf", "ba", "[b=0+615|a=1@10,0+571]"),
        ("tests/fonts/rb_custom/kerx-reset-before-action.ttf", "abb", "[a=0@50,0+611|b=1+615|b=2+615]"),
        ("tests/fonts/rb_custom/kerx-coretext-arabic.ttf", "وَلَد", "[uni062F.fina=4+474|uni064E=2@-61,-28+-51|uni0644.init=2+212|uni064E=0@36,-211+-121|uni0648=0+468]"),
        ("tests/fonts/rb_custom/kerx-backwards-arabic.ttf", "وَلَد", "[uni062F.fina=4+474|uni064E=2@-61,-28+-51|uni0644.init=2+212|uni064E=0@36,-211+-121|uni0648=0+468]"),
        ("tests/fonts/rb_custom/kerx-reset-long-list.ttf", "aba", "[a=0@112,0+673|b=1@8,0+623|a=2@8,0+569]"),
        ("tests/fonts/rb_custom/kerx-reset-without-push-long-list.ttf", "baba", "[b=0@104,0+719|a=1@16,0+577|b=2+615|a=3@8,0+569]"),
        ("tests/fonts/rb_custom/kerx-reset-each-push-history.ttf", "abababababababababab", "[a=0@10,0+571|b=1@10,0+625|a=2@10,0+571|b=3@10,0+625|a=4@10,0+571|b=5@10,0+625|a=6@10,0+571|b=7@10,0+625|a=8@10,0+571|b=9@10,0+625|a=10@10,0+571|b=11@10,0+625|a=12@34,0+595|b=13@32,0+647|a=14@30,0+591|b=15@49,0+664|a=16@46,0+607|b=17@43,0+658|a=18@40,0+601|b=19@37,0+652]"),
    ];
    for (font, text, expected) in cases {
        assert_eq!(crate::shape(font, text, ""), expected, "{font}: {text:?}");
    }
}

/// A GSUB table whose `liga` feature expands glyph 0 into 255 copies of
/// itself twice, then lists `aliased` lookups that all point at one lookup
/// of `subtables` SingleSubst subtables covering glyphs 1 and 64 in turn.
/// The union of those digests admits glyph 0, so the lookup is walked at
/// every glyph of the buffer although no subtable can apply.
fn gsub_with_no_op_lookups(aliased: u16, subtables: u16) -> Vec<u8> {
    fn be16(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = u16>) {
        for value in values {
            bytes.extend_from_slice(&value.to_be_bytes());
        }
    }

    // SingleSubstFormat1 with a one-glyph coverage at 6 and delta 1.
    fn single_subst_covering(glyph: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        be16(&mut bytes, [1, 6, 1, 1, 1, glyph]);
        bytes
    }

    let covers_1 = single_subst_covering(1);
    let covers_64 = single_subst_covering(64);
    let subtable_size = covers_1.len() as u16;
    let header_size = 6 + 2 * subtables;
    let mut no_op_lookup = Vec::new();
    be16(&mut no_op_lookup, [1, 0, subtables]);
    be16(
        &mut no_op_lookup,
        (0..subtables).map(|i| header_size + (i % 2) * subtable_size),
    );
    no_op_lookup.extend_from_slice(&covers_1);
    no_op_lookup.extend_from_slice(&covers_64);

    // MultipleSubstFormat1 with a one-glyph coverage at 8 and one sequence
    // at 14, as the only subtable of a lookup.
    let mut expand_lookup = Vec::new();
    be16(&mut expand_lookup, [2, 0, 1, 8, 1, 8, 1, 14, 1, 1, 0, 255]);
    be16(&mut expand_lookup, std::iter::repeat_n(0, 255));

    // Lookups 0 and 1 expand; the rest alias the no-op lookup.
    let lookup_count = 2 + aliased;
    let no_op_offset = 2 + 2 * lookup_count;
    let expand_offset = no_op_offset + no_op_lookup.len() as u16;
    let mut lookup_list = Vec::new();
    be16(
        &mut lookup_list,
        [lookup_count, expand_offset, expand_offset],
    );
    be16(
        &mut lookup_list,
        std::iter::repeat_n(no_op_offset, usize::from(aliased)),
    );
    lookup_list.extend_from_slice(&no_op_lookup);
    lookup_list.extend_from_slice(&expand_lookup);

    let mut feature_list = Vec::new();
    be16(&mut feature_list, [1]);
    feature_list.extend_from_slice(b"liga");
    be16(&mut feature_list, [8, 0, lookup_count]);
    be16(&mut feature_list, 0..lookup_count);

    let mut script_list = Vec::new();
    be16(&mut script_list, [1]);
    script_list.extend_from_slice(b"DFLT");
    be16(&mut script_list, [8, 4, 0, 0, 0xFFFF, 1, 0]);

    let feature_list_offset = 10 + script_list.len() as u16;
    let lookup_list_offset = feature_list_offset + feature_list.len() as u16;
    let mut gsub = Vec::new();
    be16(
        &mut gsub,
        [1, 0, 10, feature_list_offset, lookup_list_offset],
    );
    gsub.extend_from_slice(&script_list);
    gsub.extend_from_slice(&feature_list);
    gsub.extend_from_slice(&lookup_list);
    gsub
}

/// Shapes "a", which maps to glyph 0, with a font of `gsub` alone.
fn shape_with_gsub(gsub: Vec<u8>) -> Buffer {
    use harfrust::font::{Blob, TableFunction};
    use std::sync::Arc;

    let gsub = Blob::from(gsub);
    let table = TableFunction::new(Arc::new(move |tag| {
        (tag == harfrust::Tag::new(b"GSUB")).then(|| gsub.clone())
    }));
    let font = Font::new(table, 0).expect("failed to build test font");
    let shaper = ShaperFont::new(&font);

    let mut buffer = Buffer::new();
    buffer.push_str("a");
    buffer.guess_segment_properties();
    shape(&shaper, &mut buffer, ShapeOptions::new()).unwrap();
    buffer
}

/// The `dist` lookups of this reduced Duployan font skip long runs of glyphs.
/// Charging each skipped glyph a full operation exhausted the limit, even for
/// this short sentence.
#[test]
fn complex_font_stays_within_the_operation_limit() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fonts/rb_custom/Duployan-Regular.dist.otf");
    let font = Font::new(fs::read(path).expect("failed to read test font"), 0)
        .expect("failed to parse test font");
    let shaper = ShaperFont::new(&font);

    let mut buffer = Buffer::new();
    buffer.push_str(
        "\u{1BC47}\u{1BC23} \u{1BC02}\u{1BC46} \
         \u{1BC06}\u{1BC44}\u{1BC09}\u{1BC05}\u{1BC0B}\u{1BC41}\u{1BC04}\u{1BC03}",
    );
    buffer.guess_segment_properties();
    shape(&shaper, &mut buffer, ShapeOptions::new()).unwrap();
    assert!(buffer.allocation_successful());
    assert_eq!(buffer.len(), 985);
}

/// A pass of a lookup over the buffer is charged to the operation limit even
/// if it applies nothing, so a feature listing such a lookup many times
/// cannot make shaping take time that the limit never sees.
#[test]
fn lookup_passes_that_apply_nothing_are_charged_to_the_operation_limit() {
    // Two expansions of one character make 65025 glyphs under an operation
    // limit of 524288, and each pass of a no-op lookup is charged for them.
    let buffer = shape_with_gsub(gsub_with_no_op_lookups(256, 63));
    assert!(!buffer.allocation_successful());

    // Without the no-op lookups the expansions alone stay within the limit.
    let buffer = shape_with_gsub(gsub_with_no_op_lookups(0, 63));
    assert!(buffer.allocation_successful());
    assert_eq!(buffer.len(), 65025);
}

fn be16(values: impl IntoIterator<Item = u16>) -> Vec<u8> {
    values.into_iter().flat_map(u16::to_be_bytes).collect()
}

/// A font mapping `a` to glyph 1 and `b` to glyph 2, with a `liga` lookup
/// holding one ChainedSequenceContextFormat1 subtable on glyph 1. Its rule
/// set claims `rule_count` rules, but every offset points at the same one:
/// `input_len` × `a`, a lookahead of `lookahead_len - 1` × `a` then `b`, and no
/// lookup records. On a run of `a` the lookahead matches until the buffer
/// ends and fails only there.
fn aliased_chain_rules_font(rule_count: u16, input_len: u16, lookahead_len: u16) -> Vec<u8> {
    let mut rule = be16([0, input_len]);
    rule.extend(be16(std::iter::repeat_n(1, usize::from(input_len) - 1)));
    rule.extend(be16([lookahead_len]));
    rule.extend(be16(std::iter::repeat_n(1, usize::from(lookahead_len) - 1)));
    rule.extend(be16([2, 0]));
    let rule_offset = 2 + 2 * rule_count;
    let mut rule_set = be16([rule_count]);
    rule_set.extend(be16(std::iter::repeat_n(
        rule_offset,
        usize::from(rule_count),
    )));
    rule_set.extend(rule);

    // Coverage of glyph 1 at offset 8 and the rule set at offset 14.
    let mut subtable = be16([1, 8, 1, 14, 1, 1, 1]);
    subtable.extend(rule_set);
    let mut lookup_list = be16([1, 4, 6, 0, 1, 8]);
    lookup_list.extend(subtable);
    let mut script_list = be16([1]);
    script_list.extend(b"DFLT");
    script_list.extend(be16([8, 4, 0, 0, 0xFFFF, 1, 0]));
    let mut feature_list = be16([1]);
    feature_list.extend(b"liga");
    feature_list.extend(be16([8, 0, 1, 0]));
    let mut gsub = be16([
        1,
        0,
        10,
        10 + script_list.len() as u16,
        10 + (script_list.len() + feature_list.len()) as u16,
    ]);
    gsub.extend(script_list);
    gsub.extend(feature_list);
    gsub.extend(lookup_list);

    // cmap format 12: a..b -> 1..2
    let mut cmap = be16([0, 1, 3, 10]);
    cmap.extend(12u32.to_be_bytes());
    cmap.extend(be16([12, 0]));
    for value in [28u32, 0, 1, u32::from(b'a'), u32::from(b'b'), 1] {
        cmap.extend(value.to_be_bytes());
    }
    // 1000 units per em, one advance for the three glyphs.
    let mut head = vec![0; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0; 36];
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes());
    let hmtx = be16([500, 0, 0, 0]);
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend(3u16.to_be_bytes());
    sfnt(&[
        (b"GSUB", gsub),
        (b"cmap", cmap),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"maxp", maxp),
    ])
}

/// Rule offsets may alias, so a rule set's count and its rules' lookahead
/// lengths can make a walk cost far more than the font's size. As in
/// HarfBuzz, the walks are not charged to the operation limit, and shaping
/// succeeds. As HarfBuzz's sanitizer does, building the lookup charges every
/// rule by its length, so a lookup aliasing a long rule thousands of times is
/// discarded instead of walked at every glyph.
#[test]
fn aliased_chain_rules_shape_without_failing() {
    let text = "a".repeat(500);
    // A rule with two input glyphs and a lookahead of `b` alone fails on the
    // pre-match; a longer lookahead matches `a`s up to the end of the buffer.
    for (rule_count, input_len, lookahead_len) in
        [(1, 2, 1), (8000, 2, 1), (1, 1, 1000), (8000, 1, 1000)]
    {
        let font_data = aliased_chain_rules_font(rule_count, input_len, lookahead_len);
        let font = Font::new(font_data, 0).expect("failed to parse test font");
        let instance = font.instance_builder().build();
        let shaping_font = ShaperFont::new(&instance);

        let mut buffer = Buffer::new();
        buffer.push_str(&text);
        buffer.guess_segment_properties();
        shape(&shaping_font, &mut buffer, ShapeOptions::new()).unwrap();

        assert!(
            buffer.allocation_successful(),
            "{rule_count} rules, input {input_len}, lookahead {lookahead_len}"
        );
    }
}

/// A contextual entry that does not advance and substitutes the marked glyph
/// flags every glyph from the mark to the current one unsafe-to-break, a walk
/// of up to 255 glyphs. The test font loops on `c` that way with its `a`
/// marked 254 glyphs back, so the loop must be charged for the walk rather
/// than one operation per turn; otherwise this run takes about 25 s in a
/// debug build instead of a tenth of a second.
#[cfg(feature = "aat")]
#[test]
fn morx_contextual_mark_substitution_loop_is_charged_for_its_walk() {
    let mut text = String::from("a");
    text.extend(std::iter::repeat_n('b', 253));
    text.push('c');
    text.extend(std::iter::repeat_n('b', 1745));
    let mut expected = String::from("[1");
    expected.extend(std::iter::repeat_n("|2", 253));
    expected.push_str("|3");
    expected.extend(std::iter::repeat_n("|2", 1745));
    expected.push(']');
    assert_eq!(
        crate::shape(
            "tests/fonts/morx-contextual-mark-loop.ttf",
            &text,
            "--no-glyph-names --no-positions --no-clusters",
        ),
        expected
    );
}

// A classic 'kern' format-1 table whose state machine uses a non-first
// initial state: the rows before it are numbered negatively (Apple's
// pre-initial-state layout). Resolving those negative state indices --
// read-fonts' StateEntry::new_state is now signed -- lets the table
// apply; before, the entry was rejected and the -100 kern was dropped.
// Matches HarfBuzz's ANT-2026-FM7UTB3Y fix (its kern-format1 in-house
// test).
#[cfg(feature = "kern")]
#[test]
fn kern_format1_non_first_initial_state_applies() {
    assert_eq!(
        crate::shape("tests/fonts/in-house/kern-format1.ttf", "ab", ""),
        "[gid1=0@-100,0+1014|gid2=1+1149]"
    );
}

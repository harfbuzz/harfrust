#![cfg(feature = "tracing")]

use harfrust::{
    font::Font, shape, Buffer, ContentType, Direction, Feature, Script, SerializeFlags,
    ShapeOptions, ShaperFont,
};
use std::sync::{Arc, Mutex};

fn instance() -> Font {
    Font::new(
        include_bytes!("../benches/fonts/Roboto-Regular.ttf").to_vec(),
        0,
    )
    .unwrap()
    .instance_builder()
    .build()
}

fn buffer(text: &str) -> Buffer {
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    buffer
}

#[test]
fn callback_observes_unicode_glyphs_and_positions() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut buffer = buffer("o\u{0301}ffice AV");
    buffer.set_not_found_glyph(Some(65_536));
    let messages = Arc::new(Mutex::new(Vec::new()));
    let captured = messages.clone();
    let mut calls = 0;
    buffer.set_message_function(Some(Box::new(move |buffer, font, message| {
        calls += 1;
        assert_eq!(buffer.not_found_glyph(), Some(65_536));
        assert_eq!(buffer.glyph_infos().len(), buffer.len());
        assert!(
            buffer.glyph_positions().is_empty() || buffer.glyph_positions().len() == buffer.len()
        );
        let snapshot = buffer.serialize(Some(font), SerializeFlags::default());
        assert_ne!(snapshot, "");
        captured.lock().unwrap().push((
            calls,
            message.to_string(),
            buffer.content_type(),
            !buffer.glyph_positions().is_empty(),
            snapshot,
        ));
        true
    })));
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    let messages = messages.lock().unwrap();
    assert_eq!(messages[0].1, "start decompose");
    assert_eq!(messages[0].4, "<U+006F=0|U+0301=0|U+0066=3|U+0066=4|U+0069=5|U+0063=6|U+0065=7|U+0020=8|U+0041=9|U+0056=10>");
    let normalization: Vec<_> = messages
        .iter()
        .filter(|(_, message, ..)| {
            message.ends_with("decompose")
                || message.ends_with("reorder")
                || message.ends_with("compose")
        })
        .map(|(_, message, ..)| message.as_str())
        .collect();
    assert_eq!(
        normalization,
        [
            "start decompose",
            "end decompose",
            "start reorder",
            "end reorder",
            "start compose",
            "end compose"
        ]
    );
    assert!(messages
        .iter()
        .any(|(_, message, content, positioned, snapshot)| {
            message == "start reorder"
                && *content == Some(ContentType::Unicode)
                && !positioned
                && snapshot.contains("U+")
        }));
    assert!(messages.iter().any(|(_, message, content, positioned, _)| {
        message.starts_with("start table GSUB")
            && *content == Some(ContentType::Glyphs)
            && !positioned
    }));
    assert!(messages.iter().any(|(_, message, _, positioned, _)| {
        message.starts_with("end table GPOS") && *positioned
    }));
    assert_eq!(messages.last().unwrap().0, messages.len());
}

#[test]
fn callback_reads_written_and_unread_glyphs_during_substitution() {
    let cases = [
        // A ligature writes fewer glyphs than it reads, so the output stays
        // in place.
        (
            include_bytes!("../benches/fonts/Roboto-Regular.ttf").as_slice(),
            "affib",
            "ligated glyph at 1",
            vec![0, 1, 4],
        ),
        // A multiple substitution writes more glyphs than it reads, so the
        // buffer has a separate output.
        (
            include_bytes!("fonts/aots/gsub2_1_simple_f1.otf").as_slice(),
            "\u{0011}\u{0012}\u{0013}",
            "multiplied glyphs at 1,2,3",
            vec![0, 1, 1, 1, 2],
        ),
    ];
    let features = ["test".parse::<Feature>().unwrap()];
    for (data, text, read_at, expected) in cases {
        let instance = Font::new(data.to_vec(), 0)
            .unwrap()
            .instance_builder()
            .build();
        let font = ShaperFont::new(&instance);
        let clusters = Arc::new(Mutex::new(Vec::new()));
        let captured = clusters.clone();
        let mut buffer = buffer(text);
        buffer.set_message_function(Some(Box::new(move |buffer, _, message| {
            if message == read_at {
                let clusters = buffer.glyph_infos().iter().map(|info| info.cluster);
                captured.lock().unwrap().extend(clusters);
            }
            true
        })));
        shape(&font, &mut buffer, ShapeOptions::new().features(&features)).unwrap();
        assert_eq!(*clusters.lock().unwrap(), expected, "{text:?}");
    }
}

#[test]
fn rejecting_gsub_matches_disabling_ligatures() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut skipped = buffer("ffi");
    skipped.set_message_function(Some(Box::new(|_, _, message| {
        !message.starts_with("start table GSUB")
    })));
    shape(&font, &mut skipped, ShapeOptions::new()).unwrap();

    let mut disabled = buffer("ffi");
    let features = ["liga=0".parse::<Feature>().unwrap()];
    shape(
        &font,
        &mut disabled,
        ShapeOptions::new().features(&features),
    )
    .unwrap();
    assert_eq!(
        skipped.serialize(Some(&font), SerializeFlags::default()),
        disabled.serialize(Some(&font), SerializeFlags::default())
    );
    assert_eq!(skipped.len(), 3);

    let mut normal = buffer("ffi");
    shape(&font, &mut normal, ShapeOptions::new()).unwrap();
    assert!(normal.len() < skipped.len());
}

#[test]
fn rejecting_lookup_skips_its_operations_and_end_message() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut buffer = buffer("ffi");
    let messages = Arc::new(Mutex::new(Vec::new()));
    let captured = messages.clone();
    buffer.set_message_function(Some(Box::new(move |_, _, message| {
        captured.lock().unwrap().push(message.to_string());
        !message.starts_with("start lookup")
    })));
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    assert_eq!(buffer.len(), 3);
    let messages = messages.lock().unwrap();
    assert!(messages
        .iter()
        .any(|message| message.starts_with("start lookup") && message.contains("feature 'liga'")));
    assert!(!messages
        .iter()
        .any(|message| message.starts_with("end lookup") || message.starts_with("ligating")));
    assert!(messages
        .iter()
        .any(|message| message.starts_with("end table GSUB")));
}

#[test]
fn return_value_from_end_messages_does_not_skip_shaping() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut normal = buffer("ffi AV");
    shape(&font, &mut normal, ShapeOptions::new()).unwrap();
    let mut traced = buffer("ffi AV");
    traced.set_message_function(Some(Box::new(|_, _, message| !message.starts_with("end"))));
    shape(&font, &mut traced, ShapeOptions::new()).unwrap();
    assert_eq!(
        traced.serialize(Some(&font), SerializeFlags::default()),
        normal.serialize(Some(&font), SerializeFlags::default())
    );
}

#[test]
fn callback_survives_reuse_and_can_be_replaced_or_removed() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut buffer = buffer("ffi");
    let calls = Arc::new(Mutex::new(0));
    let captured = calls.clone();
    buffer.set_message_function(Some(Box::new(move |_, _, _| {
        *captured.lock().unwrap() += 1;
        true
    })));
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    let first = *calls.lock().unwrap();
    assert!(first > 0);
    for reset in [false, true] {
        if reset {
            buffer.reset();
        } else {
            buffer.clear();
        }
        buffer.push_str("ffi");
        buffer.guess_segment_properties();
        shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    }
    assert_eq!(*calls.lock().unwrap(), first * 3);
    let replacement_calls = Arc::new(Mutex::new(0));
    let captured = replacement_calls.clone();
    buffer.set_message_function(Some(Box::new(move |_, _, _| {
        *captured.lock().unwrap() += 1;
        true
    })));
    buffer.clear();
    buffer.push_str("ffi");
    buffer.guess_segment_properties();
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    assert_eq!(*replacement_calls.lock().unwrap(), first);
    buffer.set_message_function(None);
    buffer.clear();
    buffer.push_str("ffi");
    buffer.guess_segment_properties();
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    assert_eq!(*calls.lock().unwrap(), first * 3);
    assert_eq!(*replacement_calls.lock().unwrap(), first);
}

#[test]
fn tracing_preserves_buffer_send_and_sync() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Buffer>();
}

#[test]
fn tracing_preserves_results_at_the_shaping_limit() {
    let instance = Font::new(
        include_bytes!("fonts/text-rendering-tests/TestGSUBThree.ttf").to_vec(),
        0,
    )
    .unwrap()
    .instance_builder()
    .build();
    let font = ShaperFont::new(&instance);
    let mut normal = buffer("lol");
    shape(&font, &mut normal, ShapeOptions::new()).unwrap();
    let mut traced = buffer("lol");
    traced.set_message_function(Some(Box::new(|buffer, _, _| {
        assert_eq!(buffer.glyph_infos().len(), buffer.len());
        true
    })));
    shape(&font, &mut traced, ShapeOptions::new()).unwrap();
    assert_eq!(
        traced.allocation_successful(),
        normal.allocation_successful()
    );
    assert_eq!(traced.len(), normal.len());
    let observed = traced.serialize(Some(&font), SerializeFlags::default());
    let expected = normal.serialize(Some(&font), SerializeFlags::default());
    assert_eq!(observed.len(), expected.len());
    // Report only the first differing byte for these very large buffers.
    assert_eq!(
        observed
            .bytes()
            .zip(expected.bytes())
            .position(|(a, b)| a != b),
        None
    );
}

#[test]
fn rejecting_composition_keeps_decomposed_glyphs() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut normal = buffer("o\u{0301}");
    // GSUB can compose the pair through ccmp independently of normalization.
    normal.set_message_function(Some(Box::new(|_, _, message| {
        !message.starts_with("start table GSUB")
    })));
    shape(&font, &mut normal, ShapeOptions::new()).unwrap();
    let mut skipped = buffer("o\u{0301}");
    let messages = Arc::new(Mutex::new(Vec::new()));
    let captured = messages.clone();
    skipped.set_message_function(Some(Box::new(move |_, _, message| {
        captured.lock().unwrap().push(message.to_string());
        message != "start compose" && !message.starts_with("start table GSUB")
    })));
    shape(&font, &mut skipped, ShapeOptions::new()).unwrap();
    assert_eq!(normal.len(), 1);
    assert_eq!(skipped.len(), 2);
    let messages = messages.lock().unwrap();
    assert!(messages.iter().any(|m| m == "start compose"));
    assert!(!messages.iter().any(|m| m == "end compose"));
}

#[test]
fn recursion_notifications_are_balanced_and_informational() {
    let instance = Font::new(
        include_bytes!("fonts/aots/gsub_context1_simple_f1.otf").to_vec(),
        0,
    )
    .unwrap()
    .instance_builder()
    .build();
    let font = ShaperFont::new(&instance);
    let features = ["test".parse::<Feature>().unwrap()];
    let mut buffer = buffer("\0\u{0014}\u{0015}\u{0016}\0");
    let messages = Arc::new(Mutex::new(Vec::new()));
    let captured = messages.clone();
    buffer.set_message_function(Some(Box::new(move |_, _, message| {
        if message.contains("recursing") {
            captured.lock().unwrap().push(message.to_string());
        }
        !message.starts_with("start recursing")
    })));
    shape(&font, &mut buffer, ShapeOptions::new().features(&features)).unwrap();
    let ids: Vec<_> = buffer
        .glyph_infos()
        .iter()
        .map(|info| info.glyph_id)
        .collect();
    assert_eq!(ids, [0, 60, 61, 62, 0]);
    assert_eq!(
        *messages.lock().unwrap(),
        [
            "start recursing to lookup 0 at 1",
            "end recursing to lookup 0",
            "start recursing to lookup 0 at 2",
            "end recursing to lookup 0",
            "start recursing to lookup 0 at 3",
            "end recursing to lookup 0",
        ]
    );
}

#[test]
fn pair_positioning_messages_cover_cached_kerning_and_general_adjustments() {
    let cases = [
        // Roboto exercises the specialized kerning paths for pair formats 1 and 2.
        (
            include_bytes!("../benches/fonts/Roboto-Regular.ttf").as_slice(),
            "At",
        ),
        (
            include_bytes!("../benches/fonts/Roboto-Regular.ttf").as_slice(),
            "AV",
        ),
        // These fixtures adjust offsets in both glyphs through the general paths.
        (
            include_bytes!("fonts/aots/gpos2_1_simple_f1.otf").as_slice(),
            "\u{0012}\u{0013}",
        ),
        (
            include_bytes!("fonts/aots/gpos2_2_font1.otf").as_slice(),
            "\u{0012}\u{0013}",
        ),
    ];
    let features = ["test".parse::<Feature>().unwrap()];
    for (data, text) in cases {
        let instance = Font::new(data.to_vec(), 0)
            .unwrap()
            .instance_builder()
            .build();
        let font = ShaperFont::new(&instance);
        let mut normal = buffer(text);
        shape(&font, &mut normal, ShapeOptions::new().features(&features)).unwrap();
        let messages = Arc::new(Mutex::new(Vec::new()));
        let captured = messages.clone();
        let mut traced = buffer(text);
        traced.set_message_function(Some(Box::new(move |_, _, message| {
            if message.contains("kerning glyphs") || message.starts_with("kerned glyphs") {
                captured.lock().unwrap().push(message.to_string());
                return false;
            }
            true
        })));
        shape(&font, &mut traced, ShapeOptions::new().features(&features)).unwrap();
        assert_eq!(
            traced.serialize(Some(&font), SerializeFlags::default()),
            normal.serialize(Some(&font), SerializeFlags::default())
        );
        assert_eq!(
            *messages.lock().unwrap(),
            [
                "try kerning glyphs at 0,1",
                "kerned glyphs at 0,1",
                "tried kerning glyphs at 0,1",
            ],
            "{text:?}"
        );
    }
}

fn cli_trace(font: &str, text: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fonts")
        .join(font);
    hr_shape::shape(path.to_str().unwrap(), text, "--trace").unwrap()
}

#[cfg(feature = "kern")]
#[test]
fn kern_subtable_and_machine_messages_nest_and_can_skip() {
    let output = cli_trace("text-rendering-tests/TestKERNOne.otf", "uT");
    let messages: Vec<_> = output
        .lines()
        .filter_map(|line| line.strip_prefix("trace: ")?.split_once("\tbuffer: "))
        .map(|(message, _)| message)
        .filter(|message| message.contains("kern") || message.contains("subtable"))
        .collect();
    assert_eq!(
        messages,
        [
            "start table kern",
            "start subtable 0",
            "start kern",
            "end kern",
            "end subtable 0",
            "end table kern"
        ]
    );
    // Missing layout tables are reported with an empty chosen-script tag.
    assert!(output.contains("start table GSUB script tag ''\tbuffer: "));
    let instance = Font::new(
        include_bytes!("fonts/text-rendering-tests/TestKERNOne.otf").to_vec(),
        0,
    )
    .unwrap()
    .instance_builder()
    .build();
    let font = ShaperFont::new(&instance);
    let mut skipped = buffer("uT");
    skipped.set_message_function(Some(Box::new(|_, _, message| message != "start kern")));
    shape(&font, &mut skipped, ShapeOptions::new()).unwrap();
    let mut disabled = buffer("uT");
    let features = ["kern=0".parse::<Feature>().unwrap()];
    shape(
        &font,
        &mut disabled,
        ShapeOptions::new().features(&features),
    )
    .unwrap();
    assert_eq!(
        skipped.serialize(Some(&font), SerializeFlags::default()),
        disabled.serialize(Some(&font), SerializeFlags::default())
    );
}

#[cfg(feature = "aat")]
#[test]
fn mort_trace_uses_the_mort_table_name() {
    let output = cli_trace("text-rendering-tests/TestAATMort.ttf", "ABCEFGX");
    assert!(output.contains("trace: start table mort\tbuffer: "));
    assert!(output.contains("trace: end table mort\tbuffer: "));
    assert!(!output.contains("table morx"));
}

#[test]
fn required_features_use_blank_trace_tags() {
    let output = cli_trace(
        "in-house/a59fd13f1525a91cbe529c882e93d9d1fbb80463.ttf",
        "AB",
    );
    assert!(output.contains("trace: start lookup 0 feature '    '\tbuffer: "));
    assert!(output.contains("trace: end lookup 0 feature '    '\tbuffer: "));
}

#[test]
fn unavailable_glyph_extents_are_omitted() {
    let instance = instance();
    let font = ShaperFont::new(&instance);
    let mut buffer = buffer("ffi");
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    assert_eq!(
        buffer.serialize(None, SerializeFlags::GLYPH_EXTENTS),
        buffer.serialize(None, SerializeFlags::default())
    );
}

/// Shapes `text` as `script`, skipping `step`, in a buffer that was shaped
/// before as Arabic.
fn reshape_without_step(
    instance: &Font,
    text: &str,
    script: Script,
    direction: Direction,
    step: &'static str,
) -> Buffer {
    let font = ShaperFont::new(instance);
    let mut buffer = buffer(&"\u{0628}".repeat(text.chars().count()));
    buffer.set_message_function(Some(Box::new(move |_, _, message| {
        !message.starts_with(step)
    })));
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    assert!(buffer.has_positions());

    for (info, c) in buffer.glyph_infos_mut().iter_mut().zip(text.chars()) {
        info.glyph_id = c.into();
    }
    buffer.set_content_type(Some(ContentType::Unicode));
    buffer.set_script(Some(script));
    buffer.set_direction(direction);
    shape(&font, &mut buffer, ShapeOptions::new()).unwrap();
    assert!(buffer.has_positions());
    buffer
}

#[test]
fn hangul_can_skip_preprocessing() {
    // Skipping this also skipped allocating a variable that was used later.
    let buffer = reshape_without_step(
        &instance(),
        "aaaa",
        Script::HANGUL,
        Direction::LeftToRight,
        "start preprocess-text",
    );
    assert_eq!(buffer.len(), 4);
}

#[test]
fn reshaping_does_not_see_earlier_positions() {
    // The Myanmar shaper sorts syllables, which expects no positions. Without
    // decomposition nothing dropped the ones of the first shaping. The font
    // has no GSUB table, as that could select the default shaper.
    let instance = Font::new(
        include_bytes!("fonts/in-house/19ccffa3076dbc603e92265cf71be7ccefd14483.ttf").to_vec(),
        0,
    )
    .unwrap()
    .instance_builder()
    .build();
    reshape_without_step(
        &instance,
        "\u{1000}\u{103C}\u{1031}",
        Script::MYANMAR,
        Direction::LeftToRight,
        "start decompose",
    );
}

#[test]
fn reshaping_does_not_see_earlier_variables() {
    // The Arabic shaper is done with its variable during GSUB.
    reshape_without_step(
        &instance(),
        "\u{0628}\u{0628}",
        Script::ARABIC,
        Direction::RightToLeft,
        "start table GSUB",
    );
}

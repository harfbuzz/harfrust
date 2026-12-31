use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

use harfrust::{Advances, Buffer, Direction, FontFuncs, ShaperFont};
use read_fonts::types::GlyphId;

fn test_font_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fonts")
        .join("rb_custom")
        .join("OpenSans.subset1.ttf")
}

fn with_test_shaper<T>(f: impl FnOnce(&ShaperFont) -> T) -> T {
    let font_data = fs::read(test_font_path()).expect("failed to read test font");
    let font = harfrust::font::Font::new(font_data, 0).expect("failed to parse test font");
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);
    f(&shaper)
}

fn with_test_shaper_from_path<T>(font_path: PathBuf, f: impl FnOnce(&ShaperFont) -> T) -> T {
    let font_data = fs::read(font_path).expect("failed to read test font");
    let font = harfrust::font::Font::new(font_data, 0).expect("failed to parse test font");
    let instance = font.instance_builder().build();
    let shaper = ShaperFont::new(&instance);
    f(&shaper)
}

fn buffer_with_text(text: &str) -> Buffer {
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    buffer
}

fn assert_positions_scaled(
    baseline: &[harfrust::GlyphPosition],
    scaled: &[harfrust::GlyphPosition],
    factor: i32,
) {
    assert_eq!(baseline.len(), scaled.len());
    for (baseline, scaled) in baseline.iter().zip(scaled) {
        assert_eq!(scaled.x_advance, baseline.x_advance * factor);
        assert_eq!(scaled.y_advance, baseline.y_advance * factor);
        assert!((scaled.x_offset - baseline.x_offset * factor).abs() <= 1);
        assert!((scaled.y_offset - baseline.y_offset * factor).abs() <= 1);
    }
}

#[derive(Default)]
struct TestOptions<'a> {
    scale: Option<i32>,
    funcs: Option<&'a dyn FontFuncs>,
}

impl<'a> TestOptions<'a> {
    fn new() -> Self {
        Self::default()
    }
    fn scale(mut self, scale: Option<i32>) -> Self {
        self.scale = scale;
        self
    }
    fn font_funcs(mut self, funcs: Option<&'a dyn FontFuncs>) -> Self {
        self.funcs = funcs;
        self
    }
}

fn shape_test(shaper: &ShaperFont<'_, '_>, mut buffer: Buffer, options: TestOptions<'_>) -> Buffer {
    let mut font = ShaperFont::new(shaper);
    if let Some(scale) = options.scale {
        font.set_scale(scale);
    }
    font.set_font_funcs(options.funcs);
    harfrust::shape(&font, &mut buffer, harfrust::ShapeOptions::new()).unwrap();
    buffer
}

#[test]
fn font_funcs_batch_advance_override_is_used_with_scale() {
    struct BatchAdvanceFuncs {
        batch_calls: Cell<usize>,
    }

    impl FontFuncs for BatchAdvanceFuncs {
        fn glyph_h_advances(&self, _: &ShaperFont, batch: Advances) {
            self.batch_calls.set(self.batch_calls.get() + 1);
            assert!(!batch.is_empty());
            for (_, advance) in batch {
                *advance = 777;
            }
        }
    }

    let funcs = BatchAdvanceFuncs {
        batch_calls: Cell::new(0),
    };

    let glyphs = with_test_shaper(|shaper| {
        shape_test(
            shaper,
            buffer_with_text("abc"),
            TestOptions::new()
                .scale(Some(i32::from(shaper.units_per_em()) * 2))
                .font_funcs(Some(&funcs)),
        )
    });

    assert!(funcs.batch_calls.get() > 0);
    assert!(!glyphs.glyph_positions().is_empty());
    assert!(glyphs
        .glyph_positions()
        .iter()
        .all(|pos| pos.x_advance == 777));
}

#[test]
fn font_funcs_advance_width_override_is_not_scaled() {
    struct AdvanceFuncs;

    impl FontFuncs for AdvanceFuncs {
        fn glyph_h_advance(&self, _: &ShaperFont, _: GlyphId) -> i32 {
            100
        }
    }

    let funcs = AdvanceFuncs;

    let glyphs = with_test_shaper(|shaper| {
        shape_test(
            shaper,
            buffer_with_text("abc"),
            TestOptions::new()
                .scale(Some(i32::from(shaper.units_per_em()) * 2))
                .font_funcs(Some(&funcs)),
        )
    });

    assert!(glyphs
        .glyph_positions()
        .iter()
        .all(|pos| pos.x_advance == 100));
}

fn aat_kern_font_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fonts")
        .join("text-rendering-tests")
        .join("TestKERNOne.otf")
}

#[test]
fn aat_kern_scale_doubles_advances_and_offsets() {
    // TestKERNOne.otf: the u-T and T-u pairs carry an AAT kern value, so
    // both advances and any x-offsets must be doubled at 2× scale.
    let (baseline, scaled) = with_test_shaper_from_path(aat_kern_font_path(), |shaper| {
        let text = "\u{0131}\u{0054}\u{0075}\u{0054}\u{0075}\u{0054}\u{0131}";
        let baseline = shape_test(shaper, buffer_with_text(text), TestOptions::new());
        let scaled = shape_test(
            shaper,
            buffer_with_text(text),
            TestOptions::new().scale(Some(i32::from(shaper.units_per_em()) * 2)),
        );
        (baseline, scaled)
    });

    assert_eq!(baseline.glyph_infos().len(), scaled.glyph_infos().len());
    assert_positions_scaled(baseline.glyph_positions(), scaled.glyph_positions(), 2);
}

#[test]
fn aat_kern_negative_scale_flips_advances() {
    let (baseline, scaled) = with_test_shaper_from_path(aat_kern_font_path(), |shaper| {
        let text = "\u{0131}\u{0054}\u{0075}\u{0054}\u{0075}\u{0054}\u{0131}";
        let baseline = shape_test(shaper, buffer_with_text(text), TestOptions::new());
        let scaled = shape_test(
            shaper,
            buffer_with_text(text),
            TestOptions::new().scale(Some(-(i32::from(shaper.units_per_em()) * 2))),
        );
        (baseline, scaled)
    });

    assert_eq!(baseline.glyph_infos().len(), scaled.glyph_infos().len());
    for (b, s) in baseline
        .glyph_positions()
        .iter()
        .zip(scaled.glyph_positions())
    {
        assert_eq!(s.x_advance, -(b.x_advance * 2));
        assert_eq!(s.y_advance, -(b.y_advance * 2));
    }
}

#[test]
fn shape_scale_doubles_positioned_output() {
    let font_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fonts")
        .join("in-house")
        .join("8228d035fcd65d62ec9728fb34f42c63be93a5d3.ttf");

    let (baseline, scaled) = with_test_shaper_from_path(font_path, |shaper| {
        let text = "x\u{0301}AVX\u{0301}";
        let baseline = shape_test(shaper, buffer_with_text(text), TestOptions::new());
        let scaled = shape_test(
            shaper,
            buffer_with_text(text),
            TestOptions::new().scale(Some(i32::from(shaper.units_per_em()) * 2)),
        );
        (baseline, scaled)
    });

    assert_eq!(baseline.glyph_infos().len(), scaled.glyph_infos().len());
    assert_eq!(
        baseline
            .glyph_infos()
            .iter()
            .map(|info| info.glyph_id)
            .collect::<Vec<_>>(),
        scaled
            .glyph_infos()
            .iter()
            .map(|info| info.glyph_id)
            .collect::<Vec<_>>()
    );
    assert_positions_scaled(baseline.glyph_positions(), scaled.glyph_positions(), 2);
}

#[test]
fn shape_negative_scale_flips_and_doubles_advances() {
    let (baseline, scaled) = with_test_shaper(|shaper| {
        let text = "abc";
        let baseline = shape_test(shaper, buffer_with_text(text), TestOptions::new());
        let scaled = shape_test(
            shaper,
            buffer_with_text(text),
            TestOptions::new().scale(Some(-(i32::from(shaper.units_per_em()) * 2))),
        );
        (baseline, scaled)
    });

    assert_eq!(baseline.glyph_infos().len(), scaled.glyph_infos().len());
    for (baseline, scaled) in baseline
        .glyph_positions()
        .iter()
        .zip(scaled.glyph_positions())
    {
        assert_eq!(scaled.x_advance, -(baseline.x_advance * 2));
        assert_eq!(scaled.y_advance, -(baseline.y_advance * 2));
    }
}

#[test]
fn variable_gpos_rounds_negative_half_deltas_up() {
    let font = harfrust::Font::new(include_bytes!("fonts/rounding.ttf").to_vec(), 0).unwrap();
    let instance = font.instance_builder().variations([("wght", 0.25)]).build();
    let features = ["kern".parse().unwrap()];
    for (scale, adjustment) in [(1000, 8), (-1000, -7), (2000, 15)] {
        let shaper = ShaperFont::new(&instance).with_scale(scale);
        for direction in [Direction::LeftToRight, Direction::TopToBottom] {
            let mut buffer = buffer_with_text("AB");
            buffer.set_direction(direction);
            harfrust::shape(
                &shaper,
                &mut buffer,
                harfrust::ShapeOptions::new().features(&features),
            )
            .unwrap();
            let first = buffer.glyph_positions()[0];
            let second = buffer.glyph_positions()[1];
            if direction == Direction::LeftToRight {
                assert_eq!(first.x_advance - second.x_advance, adjustment);
                assert_eq!(first.x_offset, adjustment);
                assert_eq!(first.y_offset, adjustment);
            } else {
                assert_eq!(first.y_advance - second.y_advance, -adjustment);
                assert_eq!(first.x_offset - second.x_offset, adjustment);
                assert_eq!(first.y_offset - second.y_offset, adjustment);
            }
        }
    }
}

#[test]
fn fallback_mark_gap_is_rounded_after_scaling() {
    let font_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fonts")
        .join("in-house")
        .join("96f3faa6073bb9ea911e6478716c117667300750.ttf");

    with_test_shaper_from_path(font_path, |shaper| {
        // The font has 1000 units per em, so the gap is not a whole number of
        // font units.
        for (scale, above, below) in [
            (1000, 562, -62),
            (1300, 731, -81),
            (16000, 9000, -1000),
            (-16000, -9000, 1000),
        ] {
            for (text, y_offset) in [("o\u{0301}", above), ("o\u{0323}", below)] {
                let buffer = shape_test(
                    shaper,
                    buffer_with_text(text),
                    TestOptions::new().scale(Some(scale)),
                );
                assert_eq!(buffer.glyph_positions()[1].y_offset, y_offset);
            }
        }
    });
}

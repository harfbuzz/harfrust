//! Rust implementation of hb-info.
//! <https://github.com/harfbuzz/harfbuzz/blob/main/util/hb-info.cc>

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use harfrust::font::{Font, Format, Kind, NormalizedCoord, Variation};
use harfrust::{Direction, GlyphId, Language, ParseSetting, Script, ShaperFont, Tag};
use read_fonts::tables::base::BaseAxis;
use read_fonts::tables::layout::{DeviceOrVariationIndex, FeatureList, FeatureParams, ScriptList};
use read_fonts::tables::stat::AxisValue;
use read_fonts::types::NameId;
use read_fonts::{FontRef, TableProvider};

mod name_language;

#[derive(Clone, Parser)]
#[command(
    name = "hr-info",
    version,
    about = "Query font information using HarfRust",
    long_about = "Queries font file for various information. If no query option is specified, --show-all is assumed."
)]
#[allow(clippy::struct_excessive_bools)]
pub struct Args {
    /// Font file path
    #[arg(value_name = "FONT-FILE")]
    font_file_pos: Option<PathBuf>,

    /// Set font file-name
    #[arg(long)]
    font_file: Option<PathBuf>,

    /// Set face index
    #[arg(short = 'y', long, default_value_t = 0)]
    face_index: u32,

    /// Font size, one or two integers, or 'upem'
    #[arg(long, value_parser = parse_font_size)]
    font_size: Option<FontSize>,

    /// Set font point-size
    #[arg(long)]
    font_ptem: Option<f32>,

    /// Comma- or space-separated list of font variations
    #[arg(long, value_parser = Variation::parse_list)]
    variations: Vec<Vec<Variation>>,

    /// Set named-instance index
    #[arg(long)]
    named_instance: Option<u32>,

    /// Set direction (ltr/rtl/ttb/btt)
    #[arg(long, default_value = "ltr", help_heading = "Miscellaneous options")]
    direction: Direction,

    /// Set script as ISO-15924 tag; eg. 'Latn'
    #[arg(long, help_heading = "Miscellaneous options")]
    script: Option<Script>,

    /// Set language as BCP 47 tag; eg. 'en' [default: $LANG]
    #[arg(long, help_heading = "Miscellaneous options")]
    language: Option<Language>,

    /// Set OpenType script tag; eg. 'latn'
    #[arg(long, help_heading = "Miscellaneous options")]
    ot_script: Option<String>,

    /// Set OpenType language tag; eg. 'ENG'
    #[arg(long, help_heading = "Miscellaneous options")]
    ot_language: Option<String>,

    /// Show everything
    #[arg(short = 'a', long, help_heading = "Query options")]
    all: bool,

    /// Show all short information (default)
    #[arg(long, help_heading = "Query options")]
    show_all: bool,
    /// Show face count
    #[arg(long, help_heading = "Query options")]
    show_face_count: bool,
    /// Show family name
    #[arg(long, help_heading = "Query options")]
    show_family: bool,
    /// Show subfamily name
    #[arg(long, help_heading = "Query options")]
    show_subfamily: bool,
    /// Show unique name
    #[arg(long, help_heading = "Query options")]
    show_unique_name: bool,
    /// Show full name
    #[arg(long, help_heading = "Query options")]
    show_full_name: bool,
    /// Show Postscript name
    #[arg(long, help_heading = "Query options")]
    show_postscript_name: bool,
    /// Show version
    #[arg(long, help_heading = "Query options")]
    show_version: bool,
    /// Show technology
    #[arg(long, help_heading = "Query options")]
    show_technology: bool,
    /// Show Unicode count
    #[arg(long, help_heading = "Query options")]
    show_unicode_count: bool,
    /// Show glyph count
    #[arg(long, help_heading = "Query options")]
    show_glyph_count: bool,
    /// Show Units-Per-EM
    #[arg(long, help_heading = "Query options")]
    show_upem: bool,
    /// Show extents
    #[arg(long, help_heading = "Query options")]
    show_extents: bool,

    /// Get name, by name id; eg. '13'
    #[arg(long, value_name = "NAME-ID", help_heading = "Query options")]
    get_name: Vec<String>,
    /// Get style, by style tag; eg. 'wght'
    #[arg(long, value_name = "TAG", help_heading = "Query options")]
    get_style: Vec<String>,
    /// Get metric, by metric tag; eg. 'hasc'
    #[arg(long, value_name = "TAG", help_heading = "Query options")]
    get_metric: Vec<String>,
    /// Get baseline, by baseline tag; eg. 'hang'
    #[arg(long, value_name = "TAG", help_heading = "Query options")]
    get_baseline: Vec<String>,
    /// Get meta information, by tag; eg. 'dlng'
    #[arg(long, value_name = "TAG", help_heading = "Query options")]
    get_meta: Vec<String>,
    /// Get font table, by tag; eg. 'cmap'
    #[arg(long, value_name = "TAG", help_heading = "Query options")]
    get_table: Option<String>,

    /// List all long information
    #[arg(long, help_heading = "Query options")]
    list_all: bool,
    /// List names
    #[arg(long, help_heading = "Query options")]
    list_names: bool,
    /// List style
    #[arg(long, help_heading = "Query options")]
    list_style: bool,
    /// List metrics
    #[arg(long, help_heading = "Query options")]
    list_metrics: bool,
    /// List baselines
    #[arg(long, help_heading = "Query options")]
    list_baselines: bool,
    /// List tables
    #[arg(short = 'l', long, help_heading = "Query options")]
    list_tables: bool,
    /// List characters
    #[arg(long, help_heading = "Query options")]
    list_unicodes: bool,
    /// List glyphs
    #[arg(long, help_heading = "Query options")]
    list_glyphs: bool,
    /// List layout scripts
    #[arg(long, help_heading = "Query options")]
    list_scripts: bool,
    /// List layout features
    #[arg(long, help_heading = "Query options")]
    list_features: bool,
    /// List variations
    #[arg(long, help_heading = "Query options")]
    list_variations: bool,
    /// List color palettes
    #[arg(long, help_heading = "Query options")]
    list_palettes: bool,
    /// List meta information
    #[arg(long, help_heading = "Query options")]
    list_meta: bool,

    /// Generate machine-readable output
    #[arg(short = 'q', long)]
    quiet: bool,

    /// Ignored; accepted for hb-info compatibility
    #[arg(long, hide = true)]
    font_funcs: Option<String>,

    /// Ignored; accepted for hb-info compatibility
    #[arg(long, hide = true)]
    face_loader: Option<String>,
}

#[derive(Clone, Copy)]
enum FontSize {
    Upem,
    Scale(i32, i32),
}

fn parse_font_size(value: &str) -> Result<FontSize, String> {
    if value == "upem" {
        return Ok(FontSize::Upem);
    }
    let (x, y) = value.split_once([',', ' ']).unwrap_or((value, value));
    let parse = |value: &str| value.trim().parse::<i32>().map_err(|e| e.to_string());
    Ok(FontSize::Scale(parse(x)?, parse(y)?))
}

/// Parses command-line arguments and runs the `hr-info` command.
///
/// # Errors
///
/// Returns an error string if argument parsing, font loading, or output writing fails.
pub fn try_main() -> Result<(), String> {
    let args = Args::parse();
    let output = render(&args)?;
    io::stdout()
        .lock()
        .write_all(&output)
        .map_err(|e| format!("Error: writing stdout: {e}"))
}

/// Parses `hr-info` arguments from an iterator and returns the output.
///
/// # Errors
///
/// Returns an error string if argument parsing or font loading fails.
pub fn run_from_args<I, T>(args: I) -> Result<Vec<u8>, String>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args = Args::try_parse_from(args).map_err(|e| e.to_string())?;
    render(&args)
}

/// Runs the queries in `args` and returns what `hr-info` would print.
///
/// The output is bytes rather than a string because `--get-table` and
/// `--get-meta` write font data verbatim.
///
/// # Errors
///
/// Returns an error string if the font cannot be loaded.
pub fn render(args: &Args) -> Result<Vec<u8>, String> {
    let font_path = args
        .font_file
        .as_ref()
        .or(args.font_file_pos.as_ref())
        .ok_or("Error: font is not set.")?;
    if !font_path.exists() {
        return Err(format!("Error: '{}' does not exist.", font_path.display()));
    }
    let data = std::fs::read(font_path)
        .map_err(|e| format!("Error: cannot read '{}': {e}", font_path.display()))?;
    let data: Arc<Vec<u8>> = Arc::new(data);
    let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = data.clone();
    // As in HarfBuzz, the high half of the index selects a named instance,
    // counting from one.
    let font = Font::new(blob, args.face_index & 0xFFFF)
        .ok_or_else(|| format!("hr-info: {}: Failed loading font face", font_path.display()))?;

    let variations: Vec<Variation> = args.variations.iter().flatten().copied().collect();
    let named_instance = args
        .named_instance
        .or_else(|| (args.face_index >> 16).checked_sub(1));
    let builder = font.instance_builder();
    let font = match named_instance {
        Some(index) => builder
            .named_instance_with_overrides(index, variations.iter().copied())
            .build(),
        None => builder.variations(variations.iter().copied()).build(),
    };

    let mut info = Info::new(args, &data, &font, named_instance, &variations);
    info.run();
    Ok(info.out)
}

/// A query to run, in the order `hb-info` runs them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Query {
    FaceCount,
    Family,
    Subfamily,
    UniqueName,
    FullName,
    PostscriptName,
    Version,
    Technology,
    UnicodeCount,
    GlyphCount,
    Upem,
    Extents,
    GetName,
    GetStyle,
    GetMetric,
    GetBaseline,
    GetMeta,
    GetTable,
    Names,
    Style,
    Metrics,
    Baselines,
    Tables,
    Unicodes,
    Glyphs,
    Scripts,
    Features,
    Variations,
    Palettes,
    Meta,
}

const SHOW_QUERIES: &[Query] = &[
    Query::FaceCount,
    Query::Family,
    Query::Subfamily,
    Query::UniqueName,
    Query::FullName,
    Query::PostscriptName,
    Query::Version,
    Query::Technology,
    Query::UnicodeCount,
    Query::GlyphCount,
    Query::Upem,
    Query::Extents,
];

const LIST_QUERIES: &[Query] = &[
    Query::Names,
    Query::Style,
    Query::Metrics,
    Query::Baselines,
    Query::Tables,
    Query::Unicodes,
    Query::Glyphs,
    Query::Scripts,
    Query::Features,
    Query::Variations,
    Query::Palettes,
    Query::Meta,
];

fn requested_queries(args: &Args) -> Vec<Query> {
    let show_all = args.all || args.show_all;
    let list_all = args.all || args.list_all;
    let requested = [
        (Query::FaceCount, args.show_face_count),
        (Query::Family, args.show_family),
        (Query::Subfamily, args.show_subfamily),
        (Query::UniqueName, args.show_unique_name),
        (Query::FullName, args.show_full_name),
        (Query::PostscriptName, args.show_postscript_name),
        (Query::Version, args.show_version),
        (Query::Technology, args.show_technology),
        (Query::UnicodeCount, args.show_unicode_count),
        (Query::GlyphCount, args.show_glyph_count),
        (Query::Upem, args.show_upem),
        (Query::Extents, args.show_extents),
        (Query::GetName, !args.get_name.is_empty()),
        (Query::GetStyle, !args.get_style.is_empty()),
        (Query::GetMetric, !args.get_metric.is_empty()),
        (Query::GetBaseline, !args.get_baseline.is_empty()),
        (Query::GetMeta, !args.get_meta.is_empty()),
        (Query::GetTable, args.get_table.is_some()),
        (Query::Names, args.list_names),
        (Query::Style, args.list_style),
        (Query::Metrics, args.list_metrics),
        (Query::Baselines, args.list_baselines),
        (Query::Tables, args.list_tables),
        (Query::Unicodes, args.list_unicodes),
        (Query::Glyphs, args.list_glyphs),
        (Query::Scripts, args.list_scripts),
        (Query::Features, args.list_features),
        (Query::Variations, args.list_variations),
        (Query::Palettes, args.list_palettes),
        (Query::Meta, args.list_meta),
    ];
    requested
        .into_iter()
        .filter(|&(query, on)| {
            on || (show_all && SHOW_QUERIES.contains(&query))
                || (list_all && LIST_QUERIES.contains(&query))
        })
        .map(|(query, _)| query)
        .collect()
}

const GSUB: Tag = Tag::new(b"GSUB");
const GPOS: Tag = Tag::new(b"GPOS");
const DFLT_SCRIPT: Tag = Tag::new(b"DFLT");
const DFLT_LANGUAGE: Tag = Tag::new(b"dflt");

/// Parses a tag as `hb_tag_from_string` does: up to four bytes, padded with
/// spaces.
fn parse_tag(s: &str) -> Tag {
    let mut bytes = [b' '; 4];
    for (dest, src) in bytes.iter_mut().zip(s.bytes()) {
        *dest = src;
    }
    Tag::new(&bytes)
}

/// Parses a name ID as `atoi` does, so that anything unparsable is zero. An
/// ID out of range becomes the invalid one, which has no name.
fn parse_name_id(s: &str) -> NameId {
    let s = s.trim_start();
    let (negative, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let digits = s[..end].trim_start_matches('0');
    NameId::new(match digits {
        "" => 0,
        _ if negative => 0xFFFF,
        _ => digits.parse().unwrap_or(0xFFFF),
    })
}

/// Formats a number as C's `%g` does.
fn fmt_g(value: f64) -> String {
    if value.is_nan() {
        return if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        }
        .to_string();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    const PRECISION: i32 = 6;
    let sci = format!("{:.*e}", (PRECISION - 1) as usize, value);
    let (mantissa, exponent) = sci.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if !(-4..PRECISION).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    } else {
        let decimals = (PRECISION - 1 - exponent) as usize;
        trim(&format!("{value:.decimals$}"))
    }
}

/// Returns the default language from the locale environment, as
/// `hb_language_get_default` does.
fn default_language() -> Language {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "C".to_string());
    let canonical: String = locale
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    Language::new(canonical).unwrap_or_else(|| Language::new("c").unwrap())
}

/// Whether `language` is `specific` or a prefix of it at a subtag boundary,
/// as `hb_language_matches` does.
fn language_matches(language: &str, specific: &str) -> bool {
    specific
        .strip_prefix(language)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// How well a `name` record's encoding suits decoding, lower being better, as
/// HarfBuzz ranks them.
fn name_record_score(platform_id: u16, encoding_id: u16) -> u16 {
    const SCORES: &[(u16, u16)] = &[
        // 32-bit.
        (3, 10),
        (0, 6),
        (0, 4),
        // 16-bit.
        (3, 1),
        (0, 3),
        (0, 2),
        (0, 1),
        (0, 0),
        // Symbol.
        (3, 0),
    ];
    if (platform_id, encoding_id) == (1, 0) {
        return 10;
    }
    SCORES
        .iter()
        .position(|&ids| ids == (platform_id, encoding_id))
        .map_or(u16::MAX, |score| score as u16)
}

/// A decoded name string, with the language and encoding it came in.
struct NameEntry {
    id: NameId,
    language: Option<String>,
    score: u16,
    text: String,
}

/// A font's `hb_ot_metrics_tag_t` metrics, with the names GObject gives them.
const METRICS: &[(&[u8; 4], &str)] = &[
    (b"hasc", "horizontal-ascender"),
    (b"hdsc", "horizontal-descender"),
    (b"hlgp", "horizontal-line-gap"),
    (b"hcla", "horizontal-clipping-ascent"),
    (b"hcld", "horizontal-clipping-descent"),
    (b"vasc", "vertical-ascender"),
    (b"vdsc", "vertical-descender"),
    (b"vlgp", "vertical-line-gap"),
    (b"hcrs", "horizontal-caret-rise"),
    (b"hcrn", "horizontal-caret-run"),
    (b"hcof", "horizontal-caret-offset"),
    (b"vcrs", "vertical-caret-rise"),
    (b"vcrn", "vertical-caret-run"),
    (b"vcof", "vertical-caret-offset"),
    (b"xhgt", "x-height"),
    (b"cpht", "cap-height"),
    (b"sbxs", "subscript-em-x-size"),
    (b"sbys", "subscript-em-y-size"),
    (b"sbxo", "subscript-em-x-offset"),
    (b"sbyo", "subscript-em-y-offset"),
    (b"spxs", "superscript-em-x-size"),
    (b"spys", "superscript-em-y-size"),
    (b"spxo", "superscript-em-x-offset"),
    (b"spyo", "superscript-em-y-offset"),
    (b"strs", "strikeout-size"),
    (b"stro", "strikeout-offset"),
    (b"unds", "underline-size"),
    (b"undo", "underline-offset"),
];

/// The `hb_ot_layout_baseline_tag_t` baselines, with their GObject names.
const BASELINES: &[(&[u8; 4], &str)] = &[
    (b"romn", "roman"),
    (b"hang", "hanging"),
    (b"icfb", "ideo-face-bottom-or-left"),
    (b"icft", "ideo-face-top-or-right"),
    (b"Icfc", "ideo-face-central"),
    (b"ideo", "ideo-embox-bottom-or-left"),
    (b"idtp", "ideo-embox-top-or-right"),
    (b"Idce", "ideo-embox-central"),
    (b"math", "math"),
];

/// The `hb_style_tag_t` styles, with their GObject names.
const STYLES: &[(&[u8; 4], &str)] = &[
    (b"ital", "italic"),
    (b"opsz", "optical-size"),
    (b"slnt", "slant-angle"),
    (b"Slnt", "slant-ratio"),
    (b"wdth", "width"),
    (b"wght", "weight"),
];

/// The predefined name IDs, with their GObject names.
fn name_id_nick(id: u16) -> &'static str {
    const NICKS: &[&str] = &[
        "copyright",
        "font-family",
        "font-subfamily",
        "unique-id",
        "full-name",
        "version-string",
        "postscript-name",
        "trademark",
        "manufacturer",
        "designer",
        "description",
        "vendor-url",
        "designer-url",
        "license",
        "license-url",
        "",
        "typographic-family",
        "typographic-subfamily",
        "mac-full-name",
        "sample-text",
        "cid-findfont-name",
        "wws-family",
        "wws-subfamily",
        "light-background",
        "dark-background",
        "variations-ps-prefix",
    ];
    match id {
        0xFFFF => "invalid",
        id => NICKS.get(id as usize).copied().unwrap_or(""),
    }
}

/// The scripts whose hanging baseline is synthesized from a letter, and that
/// letter.
fn hanging_baseline_char(script: Option<Script>) -> Option<char> {
    let tag = script?.tag().to_be_bytes();
    let ch = match &tag {
        b"Beng" => 0x0995,
        b"Deva" => 0x0915,
        b"Gujr" => 0x0a95,
        b"Guru" => 0x0a15,
        b"Tibt" => 0x0f40,
        b"Limb" => 0x1901,
        b"Sylo" => 0xa807,
        b"Phag" => 0xa840,
        b"Mtei" => 0xabc0,
        b"Shrd" => 0x11191,
        b"Takr" => 0x1168c,
        b"Modi" => 0x1160e,
        b"Sidd" => 0x11590,
        b"Tirh" => 0x1148f,
        b"Marc" => 0x11c72,
        b"Newa" => 0x1140e,
        b"Soyo" => 0x11a5c,
        b"Zanb" => 0x11a0b,
        b"Dogr" => 0x1180a,
        b"Gong" => 0x11d6c,
        b"Nand" => 0x119b0,
        _ => return None,
    };
    char::from_u32(ch)
}

/// Integer extents of a glyph, as `hb_glyph_extents_t` has them: the height
/// is negative, measured upward from the bottom of the ink.
struct GlyphExtents {
    y_bearing: i32,
    height: i32,
}

/// Font-wide line extents.
struct FontExtents {
    ascender: i32,
    descender: i32,
    line_gap: i32,
}

struct Info<'a> {
    args: &'a Args,
    data: &'a [u8],
    font: &'a Font,
    shaper_font: ShaperFont<'a, 'a>,
    font_ref: Option<FontRef<'a>>,
    named_instance: Option<u32>,
    /// The user-space position set by the named instance and `--variations`,
    /// one value per axis, as `hb_font_t::design_coords` holds it.
    design_coords: Vec<f32>,
    language: Language,
    upem: i32,
    x_scale: i32,
    y_scale: i32,
    verbose: bool,
    first_item: bool,
    out: Vec<u8>,
}

macro_rules! w {
    ($info:expr, $($arg:tt)*) => {
        write!($info.out, $($arg)*).unwrap()
    };
}

impl<'a> Info<'a> {
    fn new(
        args: &'a Args,
        data: &'a [u8],
        font: &'a Font,
        named_instance: Option<u32>,
        variations: &[Variation],
    ) -> Self {
        let font_ref = matches!(font.kind(), Kind::Sfnt(..))
            .then(|| FontRef::from_index(data, args.face_index & 0xFFFF).ok())
            .flatten();

        let axes = font.axes();
        let mut design_coords: Vec<f32> = axes.iter().map(|axis| axis.default_value()).collect();
        if let Some(instance) = named_instance.and_then(|index| font.named_instances().get(index)) {
            for (coord, value) in design_coords.iter_mut().zip(instance.user_coords()) {
                *coord = value;
            }
        }
        for variation in variations {
            for axis in axes.iter().filter(|axis| axis.tag() == variation.tag) {
                design_coords[axis.index() as usize] = variation.value;
            }
        }

        let upem = i32::from(font.units_per_em());
        let (x_scale, y_scale) = match args.font_size {
            Some(FontSize::Scale(x, y)) => (x, y),
            Some(FontSize::Upem) | None => (upem, upem),
        };

        let shaper_font = ShaperFont::new(font).with_scale_separate(x_scale, y_scale);

        Self {
            args,
            data,
            font,
            shaper_font,
            font_ref,
            named_instance,
            design_coords,
            language: args.language.clone().unwrap_or_else(default_language),
            upem,
            x_scale,
            y_scale,
            verbose: !args.quiet,
            first_item: true,
            out: Vec::new(),
        }
    }

    fn run(&mut self) {
        let mut queries = requested_queries(self.args);
        let show_all = self.args.all || self.args.show_all || queries.is_empty();
        if queries.is_empty() {
            queries = SHOW_QUERIES.to_vec();
        }
        // A list that follows the short information is set off from it.
        if show_all {
            self.first_item = false;
        }
        for query in queries {
            match query {
                Query::FaceCount => self.show_face_count(),
                Query::Family => self.show_name("Family", NameId::FAMILY_NAME),
                Query::Subfamily => self.show_subfamily(),
                Query::UniqueName => self.show_name("Unique name", NameId::UNIQUE_ID),
                Query::FullName => self.show_name("Full name", NameId::FULL_NAME),
                Query::PostscriptName => self.show_postscript_name(),
                Query::Version => self.show_name("Version", NameId::VERSION_STRING),
                Query::Technology => self.show_technology(),
                Query::UnicodeCount => self.show_unicode_count(),
                Query::GlyphCount => self.show_glyph_count(),
                Query::Upem => self.show_upem(),
                Query::Extents => self.show_extents(),
                Query::GetName => self.get_name(),
                Query::GetStyle => self.get_style(),
                Query::GetMetric => self.get_metric(),
                Query::GetBaseline => self.get_baseline(),
                Query::GetMeta => self.get_meta(),
                Query::GetTable => self.get_table(),
                Query::Names => self.list_names(),
                Query::Style => self.list_style(),
                Query::Metrics => self.list_metrics(),
                Query::Baselines => self.list_baselines(),
                Query::Tables => self.list_tables(),
                Query::Unicodes => self.list_unicodes(),
                Query::Glyphs => self.list_glyphs(),
                Query::Scripts => self.list_scripts(),
                Query::Features => self.list_features(),
                Query::Variations => self.list_variations(),
                Query::Palettes => self.list_palettes(),
                Query::Meta => self.list_meta(),
            }
        }
    }

    fn separator(&mut self) {
        if self.first_item {
            self.first_item = false;
            return;
        }
        w!(self, "\n===\n\n");
    }

    fn label(&mut self, label: &str) {
        if self.verbose {
            w!(self, "{label}: ");
        }
    }

    // Raw tables.

    fn table_data(&self, tag: Tag) -> Option<&'a [u8]> {
        let data = self.font_ref.as_ref()?.table_data(tag)?;
        Some(data.as_bytes()).filter(|data| !data.is_empty())
    }

    fn has_table(&self, tag: &[u8; 4]) -> bool {
        self.table_data(Tag::new(tag)).is_some()
    }

    fn coords(&self) -> &'a [NormalizedCoord] {
        self.font.normalized_coords()
    }

    // Names.

    /// The language of a `name` record, as HarfBuzz reads it.
    fn record_language(&self, platform_id: u16, language_id: u16) -> Option<String> {
        let table = match platform_id {
            3 => name_language::MS_LANGUAGES,
            1 => name_language::MAC_LANGUAGES,
            0 => {
                let ltag = self.font_ref.as_ref()?.ltag().ok()?;
                let (_, tag) = ltag
                    .tag_indices()
                    .find(|&(index, _)| index == u32::from(language_id))?;
                return Language::new(tag).map(|language| language.as_str().to_string());
            }
            _ => return None,
        };
        let index = table
            .binary_search_by_key(&language_id, |&(code, _)| code)
            .ok()?;
        Some(table[index].1.to_string())
    }

    /// Every decodable name with `id`, one per language, from the
    /// best-encoded record.
    fn name_entries(&self, id: NameId) -> Vec<NameEntry> {
        let Some(name) = self.font.names().get(id) else {
            return Vec::new();
        };
        let mut entries: Vec<NameEntry> = Vec::new();
        for localized in name.iter() {
            let (language, score) = match localized.sfnt_record() {
                Some(record) => {
                    // HarfBuzz drops records whose language it cannot tell,
                    // such as Unicode-platform ones without an `ltag`.
                    let Some(language) =
                        self.record_language(record.platform_id(), record.language_id())
                    else {
                        continue;
                    };
                    (
                        Some(language),
                        name_record_score(record.platform_id(), record.encoding_id()),
                    )
                }
                None => (None, 0),
            };
            match entries.iter_mut().find(|entry| entry.language == language) {
                Some(entry) if entry.score <= score => {}
                Some(entry) => {
                    entry.score = score;
                    entry.text = localized.name().to_string();
                }
                None => entries.push(NameEntry {
                    id,
                    language,
                    score,
                    text: localized.name().to_string(),
                }),
            }
        }
        entries.sort_by(|a, b| a.language.cmp(&b.language));
        entries
    }

    /// The name with `id` in `language`, as `hb_ot_name_get_utf8` finds it:
    /// in the language itself, or else in a language it refines.
    fn name_in(&self, id: NameId, language: &str) -> Option<String> {
        let entries = self.name_entries(id);
        if !matches!(self.font.kind(), Kind::Sfnt(..)) {
            // Type 1 and CFF names carry no language.
            return entries.into_iter().next().map(|entry| entry.text);
        }
        let find = |test: &dyn Fn(&str) -> bool| {
            entries
                .iter()
                .find(|entry| entry.language.as_deref().is_some_and(test))
                .map(|entry| entry.text.clone())
        };
        find(&|l| l == language).or_else(|| find(&|l| language_matches(l, language)))
    }

    /// The name with `id` in the requested language, or English, or empty.
    fn name(&self, id: NameId) -> String {
        self.name_in(id, self.language.as_str())
            .or_else(|| self.name_in(id, "en"))
            .unwrap_or_default()
    }

    fn show_name(&mut self, label: &str, id: NameId) {
        self.label(label);
        let name = self.name(id);
        w!(self, "{name}\n");
    }

    /// The name of the named instance, if one was selected, or else the
    /// font's own `default` name.
    ///
    /// An index the font has no instance for still names one, which has no
    /// name, as in HarfBuzz.
    fn instance_name(
        &self,
        default: NameId,
        instance_name: fn(&harfrust::font::variation::NamedInstance<'a>) -> Option<NameId>,
    ) -> NameId {
        let Some(index) = self.named_instance else {
            return default;
        };
        self.font
            .named_instances()
            .get(index)
            .and_then(|instance| instance_name(&instance))
            .unwrap_or(NameId::new(0xFFFF))
    }

    fn show_subfamily(&mut self) {
        let id = self.instance_name(NameId::SUBFAMILY_NAME, |instance| {
            Some(instance.subfamily_name())
        });
        self.show_name("Subfamily", id);
    }

    fn show_postscript_name(&mut self) {
        let id = self.instance_name(NameId::POSTSCRIPT_NAME, |instance| {
            instance.postscript_name()
        });
        self.show_name("Postscript name", id);
    }

    // Short information.

    fn show_face_count(&mut self) {
        let count = Format::new(self.data).map_or(0, |format| format.num_fonts());
        w!(self, "Face count: {count}\n");
    }

    fn show_technology(&mut self) {
        let postscript = matches!(self.font.kind(), Kind::Type1(_) | Kind::Cff(..));
        let lines: &[(bool, &str)] = &[
            (self.has_table(b"glyf"), "Has TrueType outlines"),
            (
                postscript || self.has_table(b"CFF ") || self.has_table(b"CFF2"),
                "Has Postscript outlines",
            ),
            (
                self.has_table(b"fpgm") || self.has_table(b"prep") || self.has_table(b"cvt "),
                "Has TrueType hinting",
            ),
            (
                self.has_table(b"GSUB") || self.has_table(b"GPOS"),
                "Has OpenType layout",
            ),
            (
                self.has_table(b"morx") || self.has_table(b"kerx"),
                "Has AAT layout",
            ),
            (self.has_table(b"Silf"), "Has Graphite layout"),
            (self.has_table(b"Wasm"), "Has WebAssembly layout"),
            (self.has_table(b"kern"), "Has legacy kerning"),
            (self.has_table(b"EBDT"), "Has monochrome bitmaps"),
            (
                self.has_table(b"CBDT") || self.has_table(b"sbix"),
                "Has color bitmaps",
            ),
            (self.has_table(b"SVG "), "Has color SVGs"),
            (self.has_table(b"COLR"), "Has color paintings"),
            (self.has_table(b"fvar"), "Has variations"),
        ];
        for &(has, line) in lines {
            if has {
                w!(self, "{line}\n");
            }
        }
    }

    fn show_unicode_count(&mut self) {
        self.label("Unicode count");
        let count = self
            .font
            .charmap()
            .unicodes()
            .map(|(codepoint, _)| codepoint)
            .collect::<BTreeSet<_>>()
            .len();
        w!(self, "{count}\n");
    }

    fn show_glyph_count(&mut self) {
        self.label("Glyph count");
        let count = self.font.num_glyphs();
        w!(self, "{count}\n");
    }

    fn show_upem(&mut self) {
        self.label("Units-Per-EM");
        let upem = self.upem;
        w!(self, "{upem}\n");
    }

    fn show_extents(&mut self) {
        let extents = self.font_extents(self.args.direction);
        self.label("Ascender");
        w!(self, "{}\n", extents.ascender);
        self.label("Descender");
        w!(self, "{}\n", extents.descender);
        self.label("Line gap");
        w!(self, "{}\n", extents.line_gap);
    }

    // Metrics.

    /// Scales a distance in font units, rounding halves up, with the same
    /// single-precision steps as HarfBuzz's `em_scalef_x`.
    #[allow(clippy::cast_precision_loss)]
    fn em_scalef(&self, value: f32, scale: i32) -> i32 {
        let mult = scale as f32 / self.upem as f32;
        (f64::from(value * mult) + 0.5).floor() as i32
    }

    /// Scales whole font units with a truncated 16.16 multiplier, as
    /// HarfBuzz's `em_scale_x` does.
    #[allow(clippy::cast_precision_loss)]
    fn em_scale(&self, value: i16, scale: i32) -> i32 {
        let mult = ((i64::from(scale) * 0x10000) as f32 / self.upem as f32) as i64;
        ((i64::from(value) * mult + 0x8000) >> 16) as i32
    }

    /// The unrounded `MVAR` delta for `tag` at the font's location.
    fn mvar_delta(&self, tag: Tag) -> f32 {
        self.font_ref
            .as_ref()
            .and_then(|font| font.mvar().ok()?.at(self.coords())?.get(tag))
            .map_or(0.0, |delta| delta.to_f64() as f32)
    }

    /// A metric as the font states it, as `hb_ot_metrics_get_position`
    /// returns it.
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    fn metric(&self, tag: Tag) -> Option<i32> {
        let font = self.font_ref.as_ref()?;
        // HarfBuzz reads a table whose identifying fields are all zero as
        // absent.
        let raw_os2 = font.os2().ok();
        let os2 = raw_os2.clone().filter(|os2| {
            os2.us_weight_class() != 0
                || os2.us_width_class() != 0
                || os2.us_first_char_index() != 0
                || os2.us_last_char_index() != 0
        });
        let os2_v2 = os2.clone().filter(|os2| {
            os2.version() >= 2
                && (os2.sx_height().unwrap_or(0) != 0 || os2.s_cap_height().unwrap_or(0) != 0)
        });
        let hhea = font.hhea().ok().filter(|hhea| hhea.version().major != 0);
        let vhea = font
            .vhea()
            .ok()
            .filter(|vhea| vhea.version().to_major_minor().0 != 0);
        let post = font
            .post()
            .ok()
            .filter(|post| post.version().to_major_minor() != (0, 0));
        let var = self.mvar_delta(tag);
        let x = |value: i32| Some(self.em_scalef(value as f32 + var, self.x_scale));
        let y = |value: i32| Some(self.em_scalef(value as f32 + var, self.y_scale));
        let use_typo = raw_os2.as_ref().is_some_and(|os2| {
            os2.fs_selection()
                .contains(read_fonts::tables::os2::SelectionFlags::USE_TYPO_METRICS)
        });
        let typo_or_hhea = |typo: fn(&read_fonts::tables::os2::Os2) -> i16,
                            hhea_value: fn(&read_fonts::tables::hhea::Hhea) -> i16,
                            fix: fn(f32) -> f32| {
            let value = match (&os2, &hhea) {
                (Some(os2), _) if use_typo => typo(os2),
                (_, Some(hhea)) => hhea_value(hhea),
                _ => return None,
            };
            Some(self.em_scalef(fix(f32::from(value) + var), self.y_scale))
        };
        let vhea_metric = |value: fn(&read_fonts::tables::vhea::Vhea) -> i16,
                           fix: fn(f32) -> f32| {
            let value = value(vhea.as_ref()?);
            Some(self.em_scalef(fix(f32::from(value) + var), self.x_scale))
        };
        let same: fn(f32) -> f32 = |v| v;
        let up: fn(f32) -> f32 = f32::abs;
        let down: fn(f32) -> f32 = |v| -v.abs();
        match &tag.to_be_bytes() {
            b"hasc" => typo_or_hhea(|os2| os2.s_typo_ascender(), |h| h.ascender().to_i16(), up),
            b"hdsc" => typo_or_hhea(
                |os2| os2.s_typo_descender(),
                |h| h.descender().to_i16(),
                down,
            ),
            b"hlgp" => typo_or_hhea(|os2| os2.s_typo_line_gap(), |h| h.line_gap().to_i16(), same),
            b"vasc" => vhea_metric(|v| v.ascender().to_i16(), up),
            b"vdsc" => vhea_metric(|v| v.descender().to_i16(), down),
            b"vlgp" => vhea_metric(|v| v.line_gap().to_i16(), same),
            b"hcla" => y(i32::from(os2?.us_win_ascent())),
            b"hcld" => y(i32::from(os2?.us_win_descent())),
            b"hcrs" => y(i32::from(hhea?.caret_slope_rise())),
            b"hcrn" => x(i32::from(hhea?.caret_slope_run())),
            b"hcof" => x(i32::from(hhea?.caret_offset())),
            b"vcrs" => x(i32::from(vhea?.caret_slope_rise())),
            b"vcrn" => y(i32::from(vhea?.caret_slope_run())),
            b"vcof" => y(i32::from(vhea?.caret_offset())),
            b"xhgt" => y(i32::from(os2_v2?.sx_height()?)),
            b"cpht" => y(i32::from(os2_v2?.s_cap_height()?)),
            b"sbxs" => x(i32::from(os2?.y_subscript_x_size())),
            b"sbys" => y(i32::from(os2?.y_subscript_y_size())),
            b"sbxo" => x(i32::from(os2?.y_subscript_x_offset())),
            b"sbyo" => y(i32::from(os2?.y_subscript_y_offset())),
            b"spxs" => x(i32::from(os2?.y_superscript_x_size())),
            b"spys" => y(i32::from(os2?.y_superscript_y_size())),
            b"spxo" => x(i32::from(os2?.y_superscript_x_offset())),
            b"spyo" => y(i32::from(os2?.y_superscript_y_offset())),
            b"strs" => y(i32::from(os2?.y_strikeout_size())),
            b"stro" => y(i32::from(os2?.y_strikeout_position())),
            b"unds" => y(i32::from(post?.underline_thickness().to_i16())),
            b"undo" => y(i32::from(post?.underline_position().to_i16())),
            // HarfBuzz's private tags for the values behind the line extents.
            b"Oasc" => y(i32::from(os2?.s_typo_ascender())),
            b"Odsc" => y(i32::from(os2?.s_typo_descender())),
            b"Olgp" => y(i32::from(os2?.s_typo_line_gap())),
            b"Hasc" => y(i32::from(hhea?.ascender().to_i16())),
            b"Hdsc" => y(i32::from(hhea?.descender().to_i16())),
            b"Hlgp" => y(i32::from(hhea?.line_gap().to_i16())),
            _ => None,
        }
    }

    /// The font's line extents for `direction`, or synthesized ones, as
    /// `hb_font_get_extents_for_direction` returns them.
    fn font_extents(&self, direction: Direction) -> FontExtents {
        let tags: [&[u8; 4]; 3] = if direction.is_vertical() {
            [b"vasc", b"vdsc", b"vlgp"]
        } else {
            [b"hasc", b"hdsc", b"hlgp"]
        };
        let [ascender, descender, line_gap] = tags.map(|tag| self.metric(Tag::new(tag)));
        if let (Some(ascender), Some(descender), Some(line_gap)) = (ascender, descender, line_gap) {
            return FontExtents {
                ascender,
                descender,
                line_gap,
            };
        }
        let ascender = if direction.is_vertical() {
            self.x_scale / 2
        } else {
            (f64::from(self.y_scale) * 0.8) as i32
        };
        let scale = if direction.is_vertical() {
            self.x_scale
        } else {
            self.y_scale
        };
        FontExtents {
            ascender,
            descender: ascender - scale,
            line_gap: 0,
        }
    }

    /// The extents of the glyph `codepoint` maps to, found as shaping finds
    /// glyphs, so that legacy symbol fonts resolve as HarfBuzz resolves them.
    fn glyph_extents(&self, codepoint: char) -> Option<GlyphExtents> {
        let glyph = self.shaper_font.nominal_glyph(codepoint as u32)?;
        let extents = self.shaper_font.glyph_extents(glyph)?;
        Some(GlyphExtents {
            y_bearing: extents.y_bearing,
            height: extents.height,
        })
    }

    /// A metric, or a synthesized value where the font has none, as
    /// `hb_ot_metrics_get_position_with_fallback` returns it.
    ///
    /// A zero strikeout or underline size counts as none.
    fn metric_with_fallback(&self, tag: Tag) -> i32 {
        let bytes = tag.to_be_bytes();
        if let Some(value) = self.metric(tag) {
            if value != 0 || !matches!(&bytes, b"strs" | b"unds") {
                return value;
            }
        }
        let (x_scale, y_scale) = (i64::from(self.x_scale), i64::from(self.y_scale));
        let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        match &bytes {
            b"hasc" | b"hcla" => self.font_extents(Direction::LeftToRight).ascender,
            b"hdsc" | b"hcld" => self.font_extents(Direction::LeftToRight).descender,
            b"hlgp" => self.font_extents(Direction::LeftToRight).line_gap,
            b"vasc" => self.font_extents(Direction::TopToBottom).ascender,
            b"vdsc" => self.font_extents(Direction::TopToBottom).descender,
            b"vlgp" => self.font_extents(Direction::TopToBottom).line_gap,
            b"hcrs" | b"vcrs" => 1,
            b"xhgt" => self
                .glyph_extents('x')
                .map_or(self.y_scale / 2, |extents| extents.y_bearing),
            b"cpht" => self.glyph_extents('O').map_or(clamp(y_scale * 2 / 3), |e| {
                clamp(i64::from(e.height) + 2 * i64::from(e.y_bearing))
            }),
            b"strs" | b"unds" => self.y_scale / 18,
            b"stro" => self.metric_with_fallback(Tag::new(b"hasc")) / 2,
            b"undo" => self.y_scale.saturating_neg() / 18,
            b"sbxs" | b"spxs" => clamp(x_scale * 10 / 12),
            b"sbys" | b"spys" => clamp(y_scale * 10 / 12),
            b"sbyo" | b"spyo" => self.y_scale / 5,
            _ => 0,
        }
    }

    /// A metric, and whether it had to be synthesized, as `hb-info` reports
    /// it.
    fn metric_value(&self, tag: Tag) -> (i32, bool) {
        match self.metric(tag) {
            Some(value) => (value, false),
            None => (self.metric_with_fallback(tag), true),
        }
    }

    fn get_metric(&mut self) {
        let mut any_fallback = false;
        for name in &self.args.get_metric {
            let tag = parse_tag(name);
            self.label(&format!("Metric {tag}"));
            let (value, fallback) = self.metric_value(tag);
            any_fallback |= fallback;
            w!(self, "{value}\t{}\n", if fallback { "*" } else { "" });
        }
        if self.verbose && any_fallback {
            w!(self, "\n[*] Fallback value\n");
        }
    }

    fn list_metrics(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Metrics information:\n\n");
            w!(
                self,
                "Tag:  Name\t\t\t\tValue\n---------------------------------------------\n"
            );
        }
        let mut any_fallback = false;
        for &(tag, nick) in METRICS {
            let (value, fallback) = self.metric_value(Tag::new(tag));
            any_fallback |= fallback;
            self.tag_row(Tag::new(tag), nick);
            w!(self, "\t{value}\t{}\n", if fallback { "*" } else { "" });
        }
        if self.verbose && any_fallback {
            w!(self, "\n[*] Fallback value\n");
        }
    }

    fn tag_row(&mut self, tag: Tag, nick: &str) {
        w!(self, "{tag}");
        if self.verbose {
            w!(self, ": {nick:<33}");
        }
    }

    // Style.

    /// A style value, as `hb_style_get_value` returns it.
    fn style(&self, tag: Tag) -> f32 {
        if tag == Tag::new(b"Slnt") {
            let angle = self.style(Tag::new(b"slnt"));
            return (angle * -std::f32::consts::PI / 180.0).tan();
        }
        if let Some(axis) = self.font.axes().get_by_tag(tag) {
            return self.design_coords[axis.index() as usize];
        }
        if tag == Tag::new(b"opsz") {
            if let Some(ptem) = self.args.font_ptem.filter(|&ptem| ptem != 0.0) {
                return ptem;
            }
        }
        if let Some(value) = self.stat_value(tag) {
            return value;
        }
        let font = self.font_ref.as_ref();
        let os2 = font.and_then(|font| font.os2().ok());
        let head = font.and_then(|font| font.head().ok());
        let mac_style = head.as_ref().map_or(0, |head| head.mac_style().bits());
        match &tag.to_be_bytes() {
            b"ital" => {
                let os2_italic = os2.as_ref().is_some_and(|os2| {
                    os2.fs_selection()
                        .contains(read_fonts::tables::os2::SelectionFlags::ITALIC)
                });
                f32::from(u8::from(os2_italic || mac_style & 0x02 != 0))
            }
            b"opsz" => {
                let os2_sizes = os2.as_ref().and_then(|os2| {
                    let lower = u32::from(os2.us_lower_optical_point_size()?);
                    let upper = u32::from(os2.us_upper_optical_point_size()?);
                    (lower < upper && (1..=0xFFFE).contains(&lower) && upper >= 2)
                        .then_some((lower, upper))
                });
                if let Some((lower, upper)) = os2_sizes {
                    f64::from(lower + upper) as f32 / 40.0
                } else if let Some(design) = self.size_design() {
                    f32::from(design) / 10.0
                } else {
                    12.0
                }
            }
            b"slnt" => font
                .and_then(|font| font.post().ok())
                .map_or(0.0, |post| post.italic_angle().to_f32()),
            b"wdth" => match &os2 {
                Some(os2) => match os2.us_width_class() {
                    1 => 50.0,
                    2 => 62.5,
                    3 => 75.0,
                    4 => 87.5,
                    6 => 112.5,
                    7 => 125.0,
                    8 => 150.0,
                    9 => 200.0,
                    _ => 100.0,
                },
                None if mac_style & 0x20 != 0 => 75.0,
                None if mac_style & 0x40 != 0 => 125.0,
                None => 100.0,
            },
            b"wght" => match &os2 {
                Some(os2) => f32::from(os2.us_weight_class()),
                None if mac_style & 0x01 != 0 => 700.0,
                None => 400.0,
            },
            _ => 0.0,
        }
    }

    /// The value `STAT` gives the axis tagged `tag`, from its first axis value
    /// that applies to this font.
    fn stat_value(&self, tag: Tag) -> Option<f32> {
        let stat = self.font_ref.as_ref()?.stat().ok()?;
        let axis_index = stat
            .design_axes()
            .ok()?
            .iter()
            .position(|axis| axis.axis_tag() == tag)? as u16;
        let values = stat.offset_to_axis_values()?.ok()?;
        const OLDER_SIBLING_FONT_ATTRIBUTE: u16 = 0x0001;
        values.axis_values().iter().flatten().find_map(|value| {
            if value.flags().bits() & OLDER_SIBLING_FONT_ATTRIBUTE != 0 {
                return None;
            }
            match value {
                AxisValue::Format1(v) => (v.axis_index() == axis_index).then(|| v.value().to_f32()),
                AxisValue::Format2(v) => {
                    (v.axis_index() == axis_index).then(|| v.nominal_value().to_f32())
                }
                AxisValue::Format3(v) => (v.axis_index() == axis_index).then(|| v.value().to_f32()),
                AxisValue::Format4(v) => v
                    .axis_values()
                    .iter()
                    .find(|record| record.axis_index() == axis_index)
                    .map(|record| record.value().to_f32()),
            }
        })
    }

    /// The design size from the `GPOS` `size` feature, in decipoints.
    fn size_design(&self) -> Option<u16> {
        let (_, features) = self.layout_lists(GPOS)?;
        features
            .feature_records()
            .iter()
            .filter(|record| record.feature_tag() == Tag::new(b"size"))
            .find_map(|record| {
                let feature = record.feature(features.offset_data()).ok()?;
                match feature.feature_params()?.ok()? {
                    FeatureParams::Size(size) => Some(size.design_size()),
                    _ => None,
                }
            })
            .filter(|&design| design != 0)
    }

    fn get_style(&mut self) {
        for name in &self.args.get_style {
            let tag = parse_tag(name);
            self.label(&format!("Style {tag}"));
            let value = fmt_g(f64::from(self.style(tag)));
            w!(self, "{value}\n");
        }
    }

    fn list_style(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Style information:\n\n");
            w!(
                self,
                "Tag:  Name\t\t\t\tValue\n---------------------------------------------\n"
            );
        }
        for &(tag, nick) in STYLES {
            let value = fmt_g(f64::from(self.style(Tag::new(tag))));
            self.tag_row(Tag::new(tag), nick);
            w!(self, "\t{value}\n");
        }
    }

    // Baselines.

    /// The OpenType script and language tags to look baselines up with.
    fn baseline_tags(&self) -> Tag {
        let args = self.args;
        let (scripts, _) = Script::tags_for_language(args.script, Some(&self.language));
        let scripts = scripts.as_slice();
        if args.ot_script.is_none() && args.ot_language.is_none() {
            // As `hb_ot_layout_get_baseline2` picks, the first tag the font
            // has, or the last tag so that synthesis still knows the script.
            let has_script = |tag: Tag| {
                let Some(axis) = self.base_axis() else {
                    return false;
                };
                axis.base_script_list().is_ok_and(|list| {
                    list.base_script_records()
                        .iter()
                        .any(|record| record.base_script_tag() == tag)
                })
            };
            return scripts
                .iter()
                .copied()
                .find(|&tag| has_script(tag))
                .or_else(|| scripts.last().copied())
                .unwrap_or(DFLT_SCRIPT);
        }
        match &args.ot_script {
            Some(tag) => parse_tag(tag),
            None => scripts.last().copied().unwrap_or(Tag::new(&[0; 4])),
        }
    }

    fn base_axis(&self) -> Option<read_fonts::tables::base::Axis<'a>> {
        let base = self.font_ref.as_ref()?.base().ok()?;
        base.axis(Self::base_axis_kind(self.args.direction))
    }

    fn base_axis_kind(direction: Direction) -> BaseAxis {
        if direction.is_vertical() {
            BaseAxis::Vertical
        } else {
            BaseAxis::Horizontal
        }
    }

    /// A baseline as the font places it.
    fn baseline(&self, tag: Tag, direction: Direction, script: Tag) -> Option<i32> {
        let base = self.font_ref.as_ref()?.base().ok()?;
        let coord = base
            .axis(Self::base_axis_kind(direction))?
            .baseline_coord(tag, script)?;
        let scale = if direction.is_vertical() {
            self.x_scale
        } else {
            self.y_scale
        };
        // HarfBuzz scales and rounds the coordinate and its delta separately.
        let delta = match coord.device() {
            Some(DeviceOrVariationIndex::VariationIndex(index)) => base
                .item_var_store()
                .and_then(|store| store.ok()?.compute_delta_f64(index.into(), self.coords()))
                .unwrap_or(0.0),
            _ => 0.0,
        };
        Some(
            self.em_scale(coord.coordinate(), scale)
                .saturating_add(self.em_scalef(delta as f32, scale)),
        )
    }

    /// A baseline, or a synthesized one where the font has none, as
    /// `hb_ot_layout_get_baseline_with_fallback` returns it.
    fn baseline_with_fallback(&self, tag: Tag, direction: Direction, script: Tag) -> i32 {
        if let Some(value) = self.baseline(tag, direction, script) {
            return value;
        }
        let horizontal = direction.is_horizontal();
        let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let fallback =
            |tag: &[u8; 4]| self.baseline_with_fallback(Tag::new(tag), direction, script);
        match &tag.to_be_bytes() {
            b"math" => {
                let extents = horizontal
                    .then(|| {
                        let glyph = self
                            .shaper_font
                            .nominal_glyph(0x2212)
                            .or_else(|| self.shaper_font.nominal_glyph(u32::from('-')))?;
                        self.shaper_font.glyph_extents(glyph)
                    })
                    .flatten();
                match extents {
                    Some(extents) => extents.y_bearing.saturating_add(extents.height / 2),
                    None => self.metric_with_fallback(Tag::new(b"xhgt")) / 2,
                }
            }
            b"icft" | b"icfb" => {
                let top = i64::from(fallback(b"idtp"));
                let bottom = i64::from(fallback(b"ideo"));
                if tag == Tag::new(b"icft") {
                    clamp(top + (bottom - top) / 10)
                } else {
                    clamp(bottom + (top - bottom) / 10)
                }
            }
            b"idtp" => {
                let em = if horizontal {
                    self.y_scale
                } else {
                    self.x_scale
                };
                match self.baseline(Tag::new(b"ideo"), direction, script) {
                    Some(bottom) => bottom.saturating_add(em),
                    None => self.font_extents(direction).ascender,
                }
            }
            b"ideo" => {
                let em = if horizontal {
                    self.y_scale
                } else {
                    self.x_scale
                };
                match self.baseline(Tag::new(b"idtp"), direction, script) {
                    Some(top) => top.saturating_sub(em),
                    None => self.font_extents(direction).descender,
                }
            }
            b"hang" if horizontal => {
                match hanging_baseline_char(Script::from_ot_tag(script))
                    .and_then(|ch| self.glyph_extents(ch))
                {
                    Some(extents) => extents.y_bearing,
                    None => clamp(i64::from(self.y_scale) * 6 / 10),
                }
            }
            b"hang" => clamp(i64::from(self.x_scale) * 6 / 10),
            b"Idce" => clamp((i64::from(fallback(b"idtp")) + i64::from(fallback(b"ideo"))) / 2),
            b"Icfc" => clamp((i64::from(fallback(b"icft")) + i64::from(fallback(b"icfb"))) / 2),
            _ => 0,
        }
    }

    /// A baseline for `--direction`, `--script` and `--language`, and
    /// whether it was synthesized.
    fn baseline_value(&self, tag: Tag) -> (i32, bool) {
        let direction = self.args.direction;
        let script = self.baseline_tags();
        match self.baseline(tag, direction, script) {
            Some(value) => (value, false),
            None => (self.baseline_with_fallback(tag, direction, script), true),
        }
    }

    fn get_baseline(&mut self) {
        let mut any_fallback = false;
        for name in &self.args.get_baseline {
            let tag = parse_tag(name);
            self.label(&format!("Baseline {tag}"));
            let (value, fallback) = self.baseline_value(tag);
            any_fallback |= fallback;
            w!(self, "{value}\t{}\n", if fallback { "*" } else { "" });
        }
        if self.verbose && any_fallback {
            w!(self, "\n[*] Fallback value\n");
        }
    }

    fn list_baselines(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Baselines information:\n\n");
            w!(
                self,
                "Tag:  Name\t\t\t\tValue\n---------------------------------------------\n"
            );
        }
        let mut any_fallback = false;
        for &(tag, nick) in BASELINES {
            let (value, fallback) = self.baseline_value(Tag::new(tag));
            any_fallback |= fallback;
            self.tag_row(Tag::new(tag), nick);
            w!(self, "\t{value}\t{}\n", if fallback { "*" } else { "" });
        }
        if self.verbose && any_fallback {
            w!(self, "\n[*] Fallback value\n");
        }
    }

    // Names, meta and tables.

    fn get_name(&mut self) {
        for name in &self.args.get_name {
            self.show_name(name, parse_name_id(name));
        }
    }

    fn list_names(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Name information:\n\n");
            w!(
                self,
                "Id: Name\t\t\tText\n------------------------------------\n"
            );
        }
        let ids: BTreeSet<u16> = match self.font_ref.as_ref().and_then(|f| f.name().ok()) {
            Some(name) => name
                .name_record()
                .iter()
                .map(|record| record.name_id().to_u16())
                .collect(),
            None => (0..=7).collect(),
        };
        let mut entries: Vec<NameEntry> = ids
            .into_iter()
            .flat_map(|id| self.name_entries(NameId::new(id)))
            .collect();
        entries.sort_by(|a, b| (a.id, &a.language).cmp(&(b.id, &b.language)));
        for entry in entries {
            let id = entry.id.to_u16();
            if self.verbose {
                w!(self, "{id}: {:<27}\t{}\n", name_id_nick(id), entry.text);
            } else {
                w!(self, "{id}\t{}\n", entry.text);
            }
        }
    }

    /// The `meta` table's entries: each tag and its data.
    ///
    /// The data ends at its first NUL byte, as `hb-info` prints it as a C
    /// string.
    fn meta_entries(&self) -> Vec<(Tag, &'a [u8])> {
        let Some(data) = self.table_data(Tag::new(b"meta")) else {
            return Vec::new();
        };
        let Some(meta) = self.font_ref.as_ref().and_then(|f| f.meta().ok()) else {
            return Vec::new();
        };
        meta.data_maps()
            .iter()
            .map(|record| {
                let start = record.data_offset().to_u32() as usize;
                let end = start.saturating_add(record.data_length() as usize);
                let entry = data.get(start..end).unwrap_or_default();
                let entry = entry.split(|&byte| byte == 0).next().unwrap_or_default();
                (record.tag(), entry)
            })
            .collect()
    }

    fn get_meta(&mut self) {
        let entries = self.meta_entries();
        for name in &self.args.get_meta {
            let tag = parse_tag(name);
            let data = entries
                .iter()
                .find(|(t, _)| *t == tag)
                .map_or(&[][..], |(_, data)| *data);
            self.label(&format!("Meta {tag}"));
            self.out.extend_from_slice(data);
            w!(self, "\n");
        }
    }

    fn list_meta(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Meta information:\n");
            w!(self, "\nTag\tData\n------------\n");
        }
        for (tag, data) in self.meta_entries() {
            w!(self, "{tag}\t");
            self.out.extend_from_slice(data);
            w!(self, "\n");
        }
    }

    fn get_table(&mut self) {
        let Some(tag) = &self.args.get_table else {
            return;
        };
        if let Some(data) = self.table_data(parse_tag(tag)) {
            self.out.extend_from_slice(data);
        }
    }

    fn list_tables(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Table information:\n\n");
            w!(self, "Tag\tSize\n------------\n");
        }
        let Some(font) = &self.font_ref else {
            return;
        };
        let tags: Vec<Tag> = font
            .table_directory()
            .table_records()
            .iter()
            .map(|record| record.tag())
            .collect();
        for tag in tags {
            let size = self
                .font_ref
                .as_ref()
                .and_then(|font| font.table_data(tag))
                .map_or(0, |data| data.len());
            w!(self, "{tag} {size:>8} bytes\n");
        }
    }

    // Character and glyph sets.

    fn glyph_name(&self, glyph: GlyphId) -> String {
        self.shaper_font
            .glyph_name(glyph)
            .map_or_else(|| format!("gid{}", glyph.to_u32()), |name| name.to_string())
    }

    fn list_unicodes(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Character-set information:\n\n");
            w!(self, "Unicode\tGlyph name\n------------------\n");
        }
        let charmap = self.font.charmap();
        let mut mapping = BTreeMap::new();
        for (codepoint, glyph) in charmap.unicodes() {
            mapping.entry(codepoint).or_insert(glyph);
        }
        for (codepoint, glyph) in mapping {
            let name = self.glyph_name(glyph);
            w!(self, "U+{codepoint:04X}\t{name}\n");
        }
        let variants: BTreeMap<(u32, u32), GlyphId> = charmap
            .unicode_variants()
            .map(|(codepoint, selector, glyph)| ((selector, codepoint), glyph))
            .collect();
        for ((selector, codepoint), glyph) in variants {
            let name = self.glyph_name(glyph);
            w!(self, "U+{selector:04X},U+{codepoint:04X}\t{name}\n");
        }
    }

    fn list_glyphs(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Glyph-set information:\n\n");
            w!(self, "GlyphID\tGlyph name\n------------------\n");
        }
        for gid in 0..self.font.num_glyphs() {
            let name = self.glyph_name(GlyphId::new(gid));
            w!(self, "{gid}\t{name}\n");
        }
    }

    // Layout.

    fn layout_lists(&self, table: Tag) -> Option<(ScriptList<'a>, FeatureList<'a>)> {
        let font = self.font_ref.as_ref()?;
        if table == GSUB {
            let gsub = font.gsub().ok()?;
            Some((gsub.script_list().ok()?, gsub.feature_list().ok()?))
        } else {
            let gpos = font.gpos().ok()?;
            Some((gpos.script_list().ok()?, gpos.feature_list().ok()?))
        }
    }

    fn list_scripts(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Layout script information:\n\n");
        }
        for table in [GSUB, GPOS] {
            self.label("Table");
            w!(self, "{table}\n");
            let Some((scripts, _)) = self.layout_lists(table) else {
                continue;
            };
            for record in scripts.script_records() {
                let tag = record.script_tag();
                let script = if tag == DFLT_SCRIPT {
                    Some(Script::COMMON)
                } else {
                    Script::from_ot_tag(tag)
                };
                w!(self, "\t");
                self.label("Script");
                match script {
                    Some(script) => w!(self, "{} ({tag})\n", script.tag()),
                    None => w!(self, "\0\0\0\0 ({tag})\n"),
                }
                let Ok(script) = record.script(scripts.offset_data()) else {
                    continue;
                };
                for lang_sys in script.lang_sys_records() {
                    let tag = lang_sys.lang_sys_tag();
                    w!(self, "\t\t");
                    self.label("Language");
                    let language = Language::from_tag(tag);
                    let language = language.as_ref().map_or("(null)", |l| l.as_str());
                    w!(self, "{language} ({tag})\n");
                }
            }
        }
    }

    /// The UI label of a `ssXX` or `cvXX` feature.
    fn feature_label(&self, features: &FeatureList<'a>, index: usize) -> String {
        let label = features.feature_records().get(index).and_then(|record| {
            let feature = record.feature(features.offset_data()).ok()?;
            match feature.feature_params()?.ok()? {
                FeatureParams::StylisticSet(params) => Some(params.ui_name_id()),
                FeatureParams::CharacterVariant(params) => Some(params.feat_ui_label_name_id()),
                FeatureParams::Size(_) => None,
            }
        });
        label.map(|id| self.name(id)).unwrap_or_default()
    }

    fn feature_row(&mut self, tag: Tag, label: &str) {
        w!(self, "\t");
        self.label("Feature");
        w!(self, "{tag}");
        if !label.is_empty() {
            w!(self, "\t{label}");
        }
        w!(self, "\n");
    }

    fn list_features_no_script(&mut self) {
        if self.verbose {
            w!(
                self,
                "Showing all font features with duplicates removed.\n\n"
            );
        }
        for table in [GSUB, GPOS] {
            self.label("Table");
            w!(self, "{table}\n");
            let Some((_, features)) = self.layout_lists(table) else {
                continue;
            };
            let mut seen = BTreeSet::new();
            for (index, record) in features.feature_records().iter().enumerate() {
                let tag = record.feature_tag();
                if !seen.insert(tag) {
                    continue;
                }
                let label = self.feature_label(&features, index);
                self.feature_row(tag, &label);
            }
        }
    }

    fn list_features(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Layout features information:\n\n");
        }
        let args = self.args;
        if args.script.is_none() && args.ot_script.is_none() {
            self.list_features_no_script();
            return;
        }
        let (script_tags, language_tags) =
            Script::tags_for_language(args.script, Some(&self.language));
        let mut script_tags = script_tags.as_slice().to_vec();
        let mut language_tags = language_tags.as_slice().to_vec();
        if let Some(tag) = &args.ot_script {
            script_tags = vec![parse_tag(tag)];
        }
        if let Some(tag) = &args.ot_language {
            language_tags = vec![parse_tag(tag)];
        }

        for table in [GSUB, GPOS] {
            self.label("Table");
            w!(self, "{table}\n");
            let lists = self.layout_lists(table);

            // As `hb_ot_layout_table_select_script` chooses.
            let script = lists.as_ref().and_then(|(scripts, _)| {
                let selected = scripts.select(&script_tags)?;
                let script = scripts.get(selected.index).ok()?;
                Some((selected.tag, script.element))
            });
            // As `hb_ot_layout_script_select_language2` chooses.
            let language = script.as_ref().and_then(|(_, script)| {
                let index = language_tags
                    .iter()
                    .chain(&[DFLT_LANGUAGE])
                    .find_map(|&tag| script.lang_sys_index_for_tag(tag))?;
                let lang_sys = script.lang_sys(index).ok()?;
                Some((lang_sys.tag, lang_sys.element))
            });

            if self.verbose {
                if let Some((script_tag, _)) = &script {
                    w!(self, "\tScript: {script_tag}\n");
                    match &language {
                        Some((language_tag, _)) => w!(self, "\tLanguage: {language_tag}\n"),
                        None => w!(self, "\tLanguage: Default\n"),
                    }
                }
            }

            let Some((_, features)) = &lists else {
                continue;
            };
            let lang_sys = match (&language, &script) {
                (Some((_, lang_sys)), _) => Some(lang_sys.clone()),
                (None, Some((_, script))) => script.default_lang_sys().and_then(Result::ok),
                (None, None) => None,
            };
            let Some(lang_sys) = lang_sys else {
                continue;
            };
            for index in lang_sys.feature_indices() {
                let index = usize::from(index.get());
                // A LangSys may reference a feature the FeatureList lacks.
                let Some(record) = features.feature_records().get(index) else {
                    continue;
                };
                let tag = record.feature_tag();
                let label = self.feature_label(features, index);
                self.feature_row(tag, &label);
            }
        }
    }

    // Variations.

    fn list_variations(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Variations information:\n\n");
        }
        let axes: Vec<_> = self.font.axes().iter().collect();
        if self.verbose && !axes.is_empty() {
            w!(self, "Varitation axes:\n\n");
            w!(
                self,
                "Tag\tMinimum\tDefault\tMaximum\tName\n------------------------------------\n"
            );
        }
        let mut has_hidden = false;
        for axis in &axes {
            has_hidden |= axis.is_hidden();
            let name = self.name(axis.name());
            w!(
                self,
                "{}{}\t{}\t{}\t{}\t{name}\n",
                axis.tag(),
                if axis.is_hidden() { "*" } else { "" },
                fmt_g(f64::from(axis.min_value())),
                fmt_g(f64::from(axis.default_value())),
                fmt_g(f64::from(axis.max_value())),
            );
        }
        if self.verbose && has_hidden {
            w!(self, "\n[*] Hidden axis\n");
        }

        let instances: Vec<_> = self.font.named_instances().iter().collect();
        if instances.is_empty() {
            return;
        }
        if self.verbose {
            w!(self, "\n\nNamed instances:\n\n");
            w!(
                self,
                "Index\tName\t\t\t\tPosition\n------------------------------------------------\n"
            );
        }
        for instance in instances {
            let name = self.name(instance.subfamily_name());
            w!(self, "{}\t{name:<32}", instance.index());
            for coord in instance.user_coords() {
                w!(self, "{}, ", fmt_g(f64::from(coord)));
            }
            w!(self, "\n");
        }
    }

    // Color.

    fn list_palettes(&mut self) {
        if self.verbose {
            self.separator();
            w!(self, "Color palettes information:\n");
            w!(self, "\nPalettes:\n\n");
            w!(self, "Index\tFlags\tName\n--------------------\n");
        }
        let palettes = self.font.palettes();
        for palette in palettes.iter() {
            let flags = palette.palette_type().map_or(0, |flags| flags.bits());
            let kind = match (flags & 1 != 0, flags & 2 != 0) {
                (true, true) => "Both",
                (true, false) => "Light",
                (false, true) => "Dark",
                (false, false) => "",
            };
            let name = palette.label().map(|id| self.name(id)).unwrap_or_default();
            w!(self, "{}\t{kind}\t{name}\n", palette.index());
        }

        if self.verbose {
            w!(self, "\nColors:\n\n");
            w!(self, "Index\tName\n------------\n");
        }
        let count = palettes.get(0).map_or(0, |palette| palette.colors().len());
        for index in 0..count as u32 {
            let name = palettes
                .color_label(index)
                .map(|id| self.name(id))
                .unwrap_or_default();
            w!(self, "{index}\t{name}\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(name: &str) -> String {
        format!("{}/../harfrust/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn run(args: &[&str]) -> String {
        let mut argv = vec!["hr-info"];
        argv.extend_from_slice(args);
        String::from_utf8(run_from_args(argv).unwrap()).unwrap()
    }

    #[test]
    fn formats_like_printf_g() {
        assert_eq!(fmt_g(100.0), "100");
        assert_eq!(fmt_g(0.5), "0.5");
        assert_eq!(fmt_g(-0.0), "-0");
        assert_eq!(fmt_g(-7.5), "-7.5");
        assert_eq!(fmt_g(1_000_000.0), "1e+06");
        assert_eq!(fmt_g(123_456.7), "123457");
        assert_eq!(fmt_g(0.0001), "0.0001");
        assert_eq!(fmt_g(0.000_012_5), "1.25e-05");
        assert_eq!(fmt_g(f64::from(0.1f32)), "0.1");
    }

    #[test]
    fn shows_short_information_by_default() {
        let output = run(&[&font("benches/fonts/Roboto-Regular.ttf")]);
        assert_eq!(
            output,
            "Face count: 1\n\
             Family: Roboto\n\
             Subfamily: Regular\n\
             Unique name: Google:Roboto Regular:2017\n\
             Full name: Roboto\n\
             Postscript name: Roboto-Regular\n\
             Version: Version 2.138; 2017\n\
             Has TrueType outlines\n\
             Has OpenType layout\n\
             Unicode count: 2769\n\
             Glyph count: 3359\n\
             Units-Per-EM: 2048\n\
             Ascender: 1900\n\
             Descender: -500\n\
             Line gap: 0\n"
        );
    }

    #[test]
    fn quiet_output_drops_labels() {
        let output = run(&[
            &font("benches/fonts/Roboto-Regular.ttf"),
            "-q",
            "--show-upem",
            "--get-name=1",
            "--get-style=wght",
        ]);
        assert_eq!(output, "2048\nRoboto\n400\n");
    }

    #[test]
    fn font_size_zero_is_not_upem() {
        let font = font("benches/fonts/Roboto-Regular.ttf");
        let extents = |size: &str| run(&[&font, "-q", "--show-extents", size]);
        assert_eq!(extents("--font-size=0"), "0\n0\n0\n");
        assert_eq!(extents("--font-size=upem"), "1900\n-500\n0\n");
    }

    #[test]
    fn parses_name_ids_like_atoi() {
        let font = font("benches/fonts/Roboto-Regular.ttf");
        let name = |id: &str| run(&[&font, "-q", &format!("--get-name={id}")]);
        for id in ["1", "+1", " 1", "1x", "0001"] {
            assert_eq!(name(id), "Roboto\n", "{id:?}");
        }
        for id in ["65535", "65536", "99999999999", "-1"] {
            assert_eq!(name(id), "\n", "{id:?}");
        }
        assert_eq!(name("abc"), name("0"));
    }

    #[test]
    fn scales_like_harfbuzz() {
        assert_eq!(
            run(&[
                &font("tests/fonts/in-house/NotoSansCJK-VF.abc.ttf"),
                "-q",
                "--font-size=26",
                "--get-baseline=icft",
            ]),
            "21\t\n"
        );
        assert_eq!(
            run(&[
                &font("benches/fonts/NotoSansDevanagari-Regular.ttf"),
                "-q",
                "--font-size=75",
                "--get-metric=undo",
            ]),
            "-8\t\n"
        );
    }

    #[test]
    fn face_index_selects_a_named_instance() {
        let font = font("benches/fonts/SourceSerifVariable-Roman.ttf");
        let query = |args: &[&str]| {
            let mut argv = vec![&*font, "-q", "--show-subfamily", "--get-style=wght"];
            argv.extend_from_slice(args);
            run(&argv)
        };
        assert_eq!(query(&["--face-index=65536"]), "ExtraLight\n200\n");
        assert_eq!(
            query(&["--face-index=65536", "--named-instance=1"]),
            query(&["--named-instance=1"])
        );
    }

    #[test]
    fn gets_private_metrics() {
        assert_eq!(
            run(&[
                &font("benches/fonts/Roboto-Regular.ttf"),
                "-q",
                "--get-metric=Oasc",
                "--get-metric=Hasc",
            ]),
            "2146\t\n1900\t\n"
        );
    }

    #[test]
    fn lists_variations_and_applies_them() {
        let font = font("tests/fonts/in-house/63e224dcb3d559d590f80c83b832cfca789e5dcc.ttf");
        let output = run(&[&font, "-q", "--list-variations"]);
        assert!(output.starts_with("wght\t100\t400\t900\tWeight\n0\tThin"));
        assert!(output.contains("\n6\tBold                            700, \n"));
        assert_eq!(
            run(&[&font, "-q", "--variations=wght=900", "--get-metric=hasc"]),
            "997\t\n"
        );
        assert_eq!(
            run(&[
                &font,
                "-q",
                "--named-instance=1",
                "--show-subfamily",
                "--get-style=wght",
                "--get-style=wdth",
            ]),
            "ExtraLight\n200\n100\n"
        );
    }

    #[test]
    fn lists_baselines_with_fallbacks() {
        let font = font("tests/fonts/in-house/6991b13ce889466be6de3f66e891de2bc0f117ee.ttf");
        assert_eq!(
            run(&[&font, "-q", "--list-baselines"]),
            "romn\t0\t\nhang\t600\t*\nicfb\t-74\t\nicft\t834\t\nIcfc\t380\t*\n\
             ideo\t-120\t\nidtp\t880\t*\nIdce\t380\t*\nmath\t271\t*\n"
        );
    }

    #[test]
    fn lists_features_for_a_script() {
        let font = font("tests/fonts/in-house/NotoSans-VF.abc.ttf");
        let output = run(&[
            &font,
            "-q",
            "--script=Latn",
            "--language=tr",
            "--list-features",
        ]);
        assert!(output.starts_with("GSUB\nGPOS\n\tkern\n"));
    }

    #[test]
    fn script_from_ot_tag_mirrors_harfbuzz() {
        assert_eq!(Script::from_ot_tag(Tag::new(b"DFLT")), None);
        assert_eq!(
            Script::from_ot_tag(Tag::new(b"dev2")),
            Some(Script::DEVANAGARI)
        );
        assert_eq!(Script::from_ot_tag(Tag::new(b"nko ")), Some(Script::NKO));
        assert_eq!(
            Script::from_ot_tag(Tag::new(b"kana")),
            Some(Script::KATAKANA)
        );
    }

    #[test]
    fn missing_font_is_an_error() {
        let error = run_from_args(["hr-info", "/nonexistent.ttf"]).unwrap_err();
        assert!(error.contains("does not exist"));
    }
}

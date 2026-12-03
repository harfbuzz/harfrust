use crate::{text_parser::TextParser, Direction, Feature, Language, Script};
use alloc::vec::Vec;
use read_fonts::model::Variation;

/// Parses a HarfBuzz-style setting from text.
///
/// This includes font variations, whose type is defined by `read-fonts` and
/// therefore cannot implement [`FromStr`](core::str::FromStr) here.
pub trait ParseSetting: Sized {
    /// Parses a setting from its textual representation.
    ///
    /// # Errors
    ///
    /// Returns an error if the text is not a valid setting.
    fn parse_setting(s: &str) -> Result<Self, &'static str>;

    /// Parses comma- or space-separated settings in input order.
    /// A comma-delimited item can include a CSS value, as in `"liga" 0`.
    ///
    /// # Errors
    ///
    /// Returns an error if an item cannot be parsed as one or more settings.
    fn parse_list(s: &str) -> Result<Vec<Self>, &'static str> {
        let mut s = s.trim();
        if let Some(quote @ ('\'' | '"')) = s.chars().next() {
            if let Some(inner) = s[1..].strip_suffix(quote) {
                if !inner.contains(quote) {
                    s = inner;
                }
            }
        }
        let mut settings = Vec::new();
        for item in s.split(',').map(str::trim).filter(|item| !item.is_empty()) {
            if let Ok(setting) = Self::parse_setting(item) {
                settings.push(setting);
            } else {
                for word in item.split_ascii_whitespace() {
                    settings.push(Self::parse_setting(word)?);
                }
            }
        }
        Ok(settings)
    }
}

impl ParseSetting for Direction {
    fn parse_setting(s: &str) -> Result<Self, &'static str> {
        s.parse()
    }
}

impl ParseSetting for Script {
    fn parse_setting(s: &str) -> Result<Self, &'static str> {
        s.parse()
    }
}

impl ParseSetting for Language {
    fn parse_setting(s: &str) -> Result<Self, &'static str> {
        s.parse()
    }
}

impl ParseSetting for Feature {
    fn parse_setting(s: &str) -> Result<Self, &'static str> {
        s.parse()
    }
}

impl ParseSetting for Variation {
    fn parse_setting(s: &str) -> Result<Self, &'static str> {
        fn parse(s: &str) -> Option<Variation> {
            if s.is_empty() {
                return None;
            }

            let mut p = TextParser::new(s);
            p.skip_spaces();
            let quote = p.consume_quote();
            let tag = p.consume_tag()?;
            if let Some(quote) = quote {
                p.consume_byte(quote)?;
            }
            p.skip_spaces();
            let _ = p.consume_byte(b'=');
            p.skip_spaces();
            let value = p.consume_f32()?;
            p.skip_spaces();
            p.at_end().then_some(Variation::new(tag, value))
        }

        parse(s).ok_or("invalid variation")
    }
}

use alloc::boxed::Box;
use core::any::Any;
use smallvec::SmallVec;

use crate::aat::map::AatMap;
use crate::once::Once;
use crate::ot::shaper::OtShaper;

use crate::ot::map::*;
use crate::LayoutData;
use crate::{
    font::Font, Direction, Feature, Language, Mask, Script, ShapePlanner, Shaper, ShaperFont, Tag,
};
use read_fonts::types::F2Dot14;

/// A reusable plan for shaping with one set of segment properties.
///
/// A plan records the shaper it was built for and the selected shaping
/// features and lookups. Reuse it with a compatible font, direction, script,
/// language, and feature set.
pub struct ShapePlan {
    pub(crate) direction: Direction,
    pub(crate) script: Option<Script>,
    pub(crate) language: Option<Language>,
    pub(crate) ot_shaper: &'static OtShaper,
    pub(crate) shaper: Shaper,
    pub(crate) ot_map: OtMap,
    pub(crate) aat_map: AatMap,
    pub(crate) data: Option<Box<dyn Any + Send + Sync>>,

    pub(crate) user_global_mask: Mask,
    pub(crate) frac_mask: Mask,
    pub(crate) numr_mask: Mask,
    pub(crate) dnom_mask: Mask,
    pub(crate) rtlm_mask: Mask,
    pub(crate) kern_mask: Mask,

    pub(crate) requested_kerning: bool,
    pub(crate) has_frac: bool,
    pub(crate) has_vert: bool,
    pub(crate) has_gpos_mark: bool,
    pub(crate) zero_marks: bool,
    pub(crate) fallback_glyph_classes: bool,
    pub(crate) fallback_mark_positioning: bool,
    pub(crate) adjust_mark_positioning_when_zeroing: bool,

    pub(crate) apply_gpos: bool,
    pub(crate) apply_fallback_kern: bool,
    pub(crate) apply_kern: bool,
    pub(crate) apply_kerx: bool,
    pub(crate) apply_morx: bool,
    pub(crate) apply_trak: bool,

    pub(crate) user_features: SmallVec<[Feature; 4]>,
}

impl ShapePlan {
    /// Builds a plan for a font and segment properties.
    ///
    /// # Panics
    ///
    /// Panics if `direction` is [`Direction::Invalid`].
    pub fn new(
        font: &Font,
        direction: Direction,
        script: Option<Script>,
        language: Option<&Language>,
        user_features: &[Feature],
    ) -> Self {
        let shaping_font = ShaperFont::new(font);
        Self::from_layout(
            shaping_font.layout(),
            direction,
            script,
            language,
            user_features,
        )
    }

    pub(crate) fn from_layout(
        layout: LayoutData<'_>,
        direction: Direction,
        script: Option<Script>,
        language: Option<&Language>,
        user_features: &[Feature],
    ) -> Self {
        assert_ne!(
            direction,
            Direction::Invalid,
            "Direction must not be Invalid"
        );
        let mut planner = ShapePlanner::new(layout, direction, script, language);
        let user_features: SmallVec<_> = plan_features(user_features).copied().collect();
        planner.collect_features(&user_features);
        planner.compile(user_features)
    }

    pub(crate) fn data<T: 'static>(&self) -> &T {
        self.data.as_ref().unwrap().downcast_ref().unwrap()
    }

    /// The direction of the text.
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// The script of the text.
    pub fn script(&self) -> Option<Script> {
        self.script
    }

    /// The language supplied when this plan was built.
    pub fn language(&self) -> Option<&Language> {
        self.language.as_ref()
    }

    /// The shaper this plan was built for.
    pub fn shaper(&self) -> Shaper {
        self.shaper
    }
}

/// A face's most recently resolved segment, shared by all its font instances.
#[derive(Default)]
pub(crate) struct LanguageCache {
    #[cfg(feature = "std")]
    last: std::sync::Mutex<Option<CachedLanguages>>,
    #[cfg(not(feature = "std"))]
    last: spin::Mutex<Option<CachedLanguages>>,
}

// A writer replaces the entry only after constructing the complete selection.
#[cfg(not(feature = "std"))]
impl core::panic::RefUnwindSafe for LanguageCache {}

struct CachedLanguages {
    script: Option<Script>,
    direction: Direction,
    language: Option<Language>,
    resolved: ResolvedLanguages,
}

/// The properties used to match a reusable [`ShapePlan`].
pub struct ShapePlanKey<'a> {
    ot: &'a crate::ot::CachedTables<'a>,
    aat: &'a crate::aat::CachedAatTables<'a>,
    cache: Option<&'a LanguageCache>,
    resolved: Once<ResolvedLanguages>,
    script: Option<Script>,
    direction: Direction,
    language: Option<&'a Language>,
    pub(crate) feature_variations: [Option<u32>; 2],
    /// The font's location, if lookup variations depend on it.
    lookup_coords: Option<&'a [F2Dot14]>,
    features: &'a [Feature],
}

impl<'a> ShapePlanKey<'a> {
    /// Creates a key for a font, script, and direction.
    #[inline]
    pub fn new(font: &'a Font, script: Option<Script>, direction: Direction) -> Self {
        let variations = font.feature_variations();
        let (ot, aat, cache) = match crate::shaper_font::layout_cache(font) {
            Some(cache) => (
                cache.ot.tables(),
                cache.aat.tables(),
                Some(&cache.languages),
            ),
            None => (
                &crate::ot::EMPTY_TABLES,
                &crate::aat::EMPTY_AAT_TABLES,
                None,
            ),
        };
        Self {
            ot,
            aat,
            cache,
            resolved: Once::new(),
            script,
            direction,
            language: None,
            feature_variations: [variations.gsub, variations.gpos],
            lookup_coords: variations
                .has_lookup_variations
                .then(|| font.normalized_coords()),
            features: &[],
        }
    }

    /// Sets the language to use for this shape plan key.
    #[inline]
    pub fn language(mut self, language: Option<&'a Language>) -> Self {
        self.language = language;
        self.resolved = Once::new();
        self
    }

    /// Sets the features to use for this shape plan key.
    #[inline]
    pub fn features(mut self, features: &'a [Feature]) -> Self {
        self.features = features;
        self
    }

    /// Matches direction, script, and language against a plan for the same face.
    /// OpenType plans accept different language tags that select the same
    /// GSUB and GPOS language systems and AAT language selectors.
    #[inline]
    pub fn matches_segment_properties(&self, plan: &ShapePlan) -> bool {
        if self.script != plan.script || self.direction != plan.direction {
            return false;
        }
        if self.language == plan.language() {
            return true;
        }
        plan.shaper == Shaper::Ot && self.resolved_languages() == plan.ot_map.languages
    }

    fn resolved_languages(&self) -> ResolvedLanguages {
        // A cache may compare this key to several plans. Resolve at most
        // once, and only when the language tags differ.
        if let Some(resolved) = self.resolved.get() {
            return *resolved;
        }
        // Contending callers can resolve independently.
        #[cfg(feature = "std")]
        let slot = self.cache.and_then(|cache| cache.last.try_lock().ok());
        #[cfg(not(feature = "std"))]
        let slot = self.cache.and_then(|cache| cache.last.try_lock());

        if let Some(Some(last)) = slot.as_deref() {
            if last.script == self.script
                && last.direction == self.direction
                && last.language.as_ref() == self.language
            {
                return last.resolved;
            }
        }
        let resolved = *self.resolved.get_or_init(|| {
            ResolvedLanguages::new(
                self.ot,
                self.aat,
                self.direction,
                self.script,
                self.language,
            )
        });
        if let Some(mut slot) = slot {
            *slot = Some(CachedLanguages {
                script: self.script,
                direction: self.direction,
                language: self.language.cloned(),
                resolved,
            });
        }
        resolved
    }

    /// Returns true if this key matches the given shape plan for the same face.
    #[inline]
    pub fn matches(&self, plan: &ShapePlan) -> bool {
        self.matches_segment_properties(plan)
            && self.feature_variations == *plan.ot_map.feature_variations()
            && self.lookup_coords == plan.ot_map.lookup_coords()
            && plan_features(self.features)
                .map(feature_key)
                .eq(plan.user_features.iter().map(feature_key))
    }
}

fn feature_key(f: &Feature) -> (Tag, u32, bool) {
    (f.tag, f.value, f.is_global())
}

// Consecutive ranges with the same setting need just one mask. Shaping
// applies the original ranges, in order, when executing the plan.
fn plan_features(features: &[Feature]) -> impl Iterator<Item = &Feature> {
    let mut previous = None;
    features.iter().filter(move |f| {
        let key = feature_key(f);
        previous.replace(key) != Some(key) || f.is_global()
    })
}

#[cfg(test)]
mod tests {
    use super::{ShapePlan, ShapePlanKey};
    #[cfg(feature = "aat")]
    use crate::ot::shaper::ZeroWidthMarks;
    use crate::{Direction, Font, Language, Script};

    #[test]
    fn keys_ignore_repeated_ranges_but_preserve_overrides() {
        use crate::{shape, Buffer, ShapeOptions, ShaperFont};

        let data =
            include_bytes!("../tests/fonts/in-house/8f0b8947e8c9bc0c11ac95d91654bd1b769e494a.ttf");
        let font = Font::new(data.as_slice(), 0).unwrap();
        let direction = Direction::LeftToRight;
        let key = || ShapePlanKey::new(&font, None, direction);
        let ranges = ["salt[0]", "salt[2]", "salt[4:]"].map(|s| s.parse().unwrap());
        let one = ShapePlan::new(&font, direction, None, None, &ranges[..1]);
        assert!(key().features(&ranges).matches(&one));
        assert!(!key().features(&[]).matches(&one));

        // The shared plan still applies every range supplied at execution.
        let mut buffer = Buffer::new();
        buffer.push_str("aaaaa");
        buffer.set_direction(direction);
        shape(
            &ShaperFont::new(&font),
            &mut buffer,
            ShapeOptions::new().plan(Some(&one)).features(&ranges),
        )
        .unwrap();
        assert_eq!(buffer.len(), 5);
        for (i, glyph) in buffer.glyph_infos().iter().enumerate() {
            assert_eq!(glyph.glyph_id, if i % 2 == 0 { 8 } else { 7 }); // a.one and a
        }

        let global = "salt".parse().unwrap();
        let overrides = [ranges[0], ranges[1], global];
        let plan = ShapePlan::new(&font, direction, None, None, &overrides);
        assert!(key().features(&overrides[1..]).matches(&plan));
        assert!(!key().features(&[global, ranges[0]]).matches(&plan));
        assert!(!key().features(&overrides).matches(&one));
        for other in ["salt[2]=2", "kern[2]"] {
            let pair = [ranges[0], other.parse().unwrap()];
            assert!(!key().features(&pair).matches(&one));
        }
    }

    fn check_languages(data: &'static [u8], first: &str, alias: &str, other: &str) {
        let font = Font::new(data, 0).unwrap();
        let script = Some(Script::LATIN);
        let direction = Direction::LeftToRight;
        let first = Language::new(first);
        let alias = Language::new(alias);
        let other = Language::new(other);
        let plan = ShapePlan::new(&font, direction, script, first.as_ref(), &[]);
        let key = ShapePlanKey::new(&font, script, direction).language(alias.as_ref());
        assert!(key.matches(&plan));
        // Reusing the builder with another language must resolve it anew.
        assert!(!key.language(other.as_ref()).matches(&plan));
        assert_eq!(plan.language(), first.as_ref());
    }

    #[test]
    fn keys_match_resolved_scripts_and_languages() {
        let gsub =
            include_bytes!("../tests/fonts/in-house/bbc24004e776f348a0f72287d24b0124867ee750.ttf");
        check_languages(gsub, "en", "de", "tr");
        check_languages(gsub, "en", "en-GB", "en-x-hbsccyrl");
        // Explicitly finding DFLT differs from falling back to it.
        check_languages(gsub, "en-x-hbscdflt", "de-x-hbscdflt", "en-x-hbsczzzz");

        let gpos = include_bytes!("../tests/fonts/rb_custom/NotoSansSinhala.subset1.otf");
        check_languages(gpos, "en", "de", "ro");
    }

    #[test]
    fn repeated_language_alias_skips_resolution() {
        let data =
            include_bytes!("../tests/fonts/in-house/bbc24004e776f348a0f72287d24b0124867ee750.ttf");
        let font = Font::new(data.as_slice(), 0).unwrap();
        let en = Language::new("en");
        let direction = Direction::LeftToRight;
        let script = Some(Script::LATIN);
        let plan = ShapePlan::new(&font, direction, script, en.as_ref(), &[]);
        let key = || ShapePlanKey::new(&font, script, direction);
        for tag in [
            Language::new("en-GB"),
            None,
            Language::new("en-GB-oxendict"),
        ] {
            assert!(key().language(tag.as_ref()).matches(&plan));
            let again = key().language(tag.as_ref());
            assert!(again.matches(&plan));
            assert!(again.resolved.get().is_none());
        }
        // The same alias needs a new selection when direction or script changes.
        let alias = Language::new("en-GB-oxendict");
        for script in [script, Some(Script::CYRILLIC)] {
            let direction = Direction::TopToBottom;
            let plan = ShapePlan::new(&font, direction, script, en.as_ref(), &[]);
            let key = ShapePlanKey::new(&font, script, direction).language(alias.as_ref());
            assert!(key.matches(&plan));
            assert!(key.resolved.get().is_some());
        }
        assert!(!key().language(Language::new("tr").as_ref()).matches(&plan));
    }

    #[cfg(feature = "aat")]
    #[test]
    fn keys_match_canonical_aat_language_prefixes() {
        let aat = include_bytes!("../tests/fonts/in-house/morx-language-canonicalization.ttf");
        check_languages(aat, "sr", "sr-Latn-RS", "zh-Hant");
        check_languages(aat, "zh-Hant", "zh-Hant-TW", "zh");
    }

    #[test]
    fn shape_plan_key_is_unwind_safe() {
        fn check<T: core::panic::UnwindSafe + core::panic::RefUnwindSafe>() {}
        check::<ShapePlanKey<'_>>();
    }

    #[test]
    fn test_shape_plan_is_send_and_sync() {
        fn ensure_send_and_sync<T: Send + Sync>() {}
        ensure_send_and_sync::<ShapePlan>();
    }

    #[cfg(feature = "aat")]
    #[test]
    fn morx_replaces_only_script_specific_shapers() {
        let data: &'static [u8] =
            include_bytes!("../tests/fonts/in-house/007e2c13e6baf28a7f1e8f981c2db0cb850b1f1f.ttf");
        let font = Font::new(data, 0).unwrap();
        let zero_width_marks = |script| {
            ShapePlan::new(&font, Direction::LeftToRight, Some(script), None, &[])
                .ot_shaper
                .zero_width_marks
        };
        assert!(zero_width_marks(Script::LATIN) == ZeroWidthMarks::ByGdefLate);
        assert!(zero_width_marks(Script::ARABIC) == ZeroWidthMarks::None);
    }
}

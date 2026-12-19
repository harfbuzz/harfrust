use core::ptr;
use smallvec::SmallVec;

use crate::aat::map::*;
use crate::ot::layout::*;
use crate::ot::map::*;
use crate::ot::shaper::*;
use crate::shaper_font::LayoutData;
use crate::{Direction, Feature, Language, Script, Shaper, Tag};

use super::plan::ShapePlan;

pub struct ShapePlanner<'a> {
    pub layout: LayoutData<'a>,
    pub direction: Direction,
    pub script: Option<Script>,
    pub language: Option<Language>,
    pub ot_map: OtMapBuilder<'a>,
    pub aat_map: AatMapBuilder,
    pub apply_morx: bool,
    pub script_zero_marks: bool,
    pub script_fallback_position: bool,
    pub shaper: &'static OtShaper,
}

impl<'a> ShapePlanner<'a> {
    pub fn new(
        layout: LayoutData<'a>,
        direction: Direction,
        script: Option<Script>,
        language: Option<&Language>,
    ) -> Self {
        let languages =
            ResolvedLanguages::new(layout.ot.tables, layout.aat, direction, script, language);
        let apply_morx = languages.apply_morx;
        let ot_map = OtMapBuilder::new(layout, languages);
        let aat_map = AatMapBuilder::new(language);

        let mut shaper = match script {
            Some(script) => categorize(
                script,
                direction,
                ot_map.chosen_script(LayoutTableKind::Gsub),
            ),
            None => &DEFAULT_SHAPER,
        };

        let script_zero_marks = shaper.zero_width_marks != ZeroWidthMarks::None;
        let script_fallback_position = shaper.fallback_position;

        // https://github.com/harfbuzz/harfbuzz/issues/1528
        if apply_morx && !ptr::eq(ptr::from_ref(shaper), ptr::from_ref(&DEFAULT_SHAPER)) {
            shaper = &DUMBER_SHAPER;
        }

        ShapePlanner {
            layout,
            direction,
            script,
            language: language.cloned(),
            ot_map,
            aat_map,
            apply_morx,
            script_zero_marks,
            script_fallback_position,
            shaper,
        }
    }

    pub fn collect_features(&mut self, user_features: &[Feature]) {
        static COMMON_FEATURES: &[(Tag, MapFeatureFlags)] = &[
            (Tag::new(b"abvm"), F_GLOBAL),
            (Tag::new(b"blwm"), F_GLOBAL),
            (Tag::new(b"ccmp"), F_GLOBAL),
            (Tag::new(b"locl"), F_GLOBAL),
            (Tag::new(b"mark"), F_GLOBAL_MANUAL_JOINERS),
            (Tag::new(b"mkmk"), F_GLOBAL_MANUAL_JOINERS),
            (Tag::new(b"rlig"), F_GLOBAL),
        ];

        static HORIZONTAL_FEATURES: &[(Tag, MapFeatureFlags)] = &[
            (Tag::new(b"calt"), F_GLOBAL),
            (Tag::new(b"clig"), F_GLOBAL),
            (Tag::new(b"curs"), F_GLOBAL),
            (Tag::new(b"dist"), F_GLOBAL),
            (Tag::new(b"kern"), F_GLOBAL_HAS_FALLBACK),
            (Tag::new(b"liga"), F_GLOBAL),
            (Tag::new(b"rclt"), F_GLOBAL),
        ];

        let empty = F_NONE;
        self.ot_map.is_simple = true;

        self.ot_map.enable_feature(Tag::new(b"rvrn"), empty, 1);
        self.ot_map.add_gsub_pause(None);

        match self.direction {
            Direction::LeftToRight => {
                self.ot_map.enable_feature(Tag::new(b"ltra"), empty, 1);
                self.ot_map.enable_feature(Tag::new(b"ltrm"), empty, 1);
            }
            Direction::RightToLeft => {
                self.ot_map.enable_feature(Tag::new(b"rtla"), empty, 1);
                self.ot_map.add_feature(Tag::new(b"rtlm"), empty, 1);
            }
            _ => {}
        }

        // Automatic fractions.
        self.ot_map.add_feature(Tag::new(b"frac"), empty, 1);
        self.ot_map.add_feature(Tag::new(b"numr"), empty, 1);
        self.ot_map.add_feature(Tag::new(b"dnom"), empty, 1);

        // Random!
        self.ot_map
            .enable_feature(Tag::new(b"rand"), F_RANDOM, OtMap::MAX_VALUE);

        // Tracking.  We enable dummy feature here just to allow disabling
        // AAT 'trak' table using features.
        // https://github.com/harfbuzz/harfbuzz/issues/1303
        self.ot_map
            .enable_feature(Tag::new(b"trak"), F_HAS_FALLBACK, 1);

        self.ot_map.enable_feature(Tag::new(b"Harf"), empty, 1); // Considered required.
        self.ot_map.enable_feature(Tag::new(b"HARF"), empty, 1); // Considered discretionary.

        if let Some(func) = self.shaper.collect_features {
            self.ot_map.is_simple = false;
            func(self);
        }

        self.ot_map.enable_feature(Tag::new(b"Buzz"), empty, 1); // Considered required.
        self.ot_map.enable_feature(Tag::new(b"BUZZ"), empty, 1); // Considered discretionary.

        for &(tag, flags) in COMMON_FEATURES {
            self.ot_map.add_feature(tag, flags, 1);
        }

        if self.direction.is_horizontal() {
            for &(tag, flags) in HORIZONTAL_FEATURES {
                self.ot_map.add_feature(tag, flags, 1);
            }
        } else {
            // Keep a fallback mask when vertical kerning is requested.
            self.ot_map
                .add_feature(Tag::new(b"vkrn"), F_GLOBAL_HAS_FALLBACK, 0);

            // We only apply `vert` feature. See:
            // https://github.com/harfbuzz/harfbuzz/commit/d71c0df2d17f4590d5611239577a6cb532c26528
            // https://lists.freedesktop.org/archives/harfbuzz/2013-August/003490.html

            // We really want to find a 'vert' feature if there's any in the font, no
            // matter which script/langsys it is listed (or not) under.
            // See various bugs referenced from:
            // https://github.com/harfbuzz/harfbuzz/issues/63
            self.ot_map
                .enable_feature(Tag::new(b"vert"), F_GLOBAL_SEARCH, 1);
        }

        if !user_features.is_empty() {
            self.ot_map.is_simple = false;
        }

        for feature in user_features {
            let flags = if feature.is_global() { F_GLOBAL } else { empty };
            self.ot_map
                .add_feature(feature.tag, flags, feature.ot_value());
        }

        if let Some(func) = self.shaper.override_features {
            func(self);
        }
    }

    pub fn compile(mut self, features: SmallVec<[Feature; 4]>) -> ShapePlan {
        let ot_map = self.ot_map.compile();
        let mut aat_map = AatMap::default();
        if self.apply_morx {
            self.aat_map.compile(self.layout.aat, &mut aat_map);
        }

        // Automatic per-glyph masks must respect explicit global feature values.
        let user_global_mask = features
            .iter()
            .filter(|f| f.is_global())
            .fold(0, |mask, f| mask | ot_map.get_mask(f.tag).0);
        let frac_mask = ot_map.get_1_mask(Tag::new(b"frac"));
        let numr_mask = ot_map.get_1_mask(Tag::new(b"numr"));
        let dnom_mask = ot_map.get_1_mask(Tag::new(b"dnom"));
        let has_frac = frac_mask != 0 || (numr_mask != 0 && dnom_mask != 0);
        let frac_mask = frac_mask & !user_global_mask;
        let numr_mask = numr_mask & !user_global_mask;
        let dnom_mask = dnom_mask & !user_global_mask;
        let has_frac = has_frac && (frac_mask | numr_mask | dnom_mask) != 0;

        let rtlm_mask = ot_map.get_1_mask(Tag::new(b"rtlm"));
        // The Unicode vertical fallback depends on whether the font has 'vert'
        // anywhere in its feature lists, even when the user disables it.
        let vert_tag = Tag::new(b"vert");
        let has_vert = self.direction.is_vertical()
            && (ot_map.get_1_mask(vert_tag) != 0
                || self
                    .layout
                    .ot
                    .layout_tables()
                    .any(|(_, table)| table.feature_index(vert_tag).is_some()));

        let horizontal = self.direction.is_horizontal();
        let kern_tag = if horizontal {
            Tag::new(b"kern")
        } else {
            Tag::new(b"vkrn")
        };
        let kern_mask = ot_map.get_mask(kern_tag).0;
        let requested_kerning = kern_mask != 0;

        let has_gpos_kern = ot_map
            .get_feature_index(LayoutTableKind::Gpos, kern_tag)
            .is_some()
            || self
                .ot_map
                .required_feature(LayoutTableKind::Gpos)
                .is_some_and(|(_, tag)| tag == kern_tag);
        let disable_gpos = self.shaper.gpos_tag.is_some()
            && self.shaper.gpos_tag != ot_map.chosen_script(LayoutTableKind::Gpos);

        // Decide who provides glyph classes. GDEF or Unicode.
        let fallback_glyph_classes = !has_glyph_classes(self.layout.ot);

        // Decide who does substitutions. GSUB, morx, or fallback.
        let apply_morx = self.apply_morx;

        let mut apply_kerx = false;
        let mut apply_kern = false;

        // Decide who does positioning. GPOS, kerx, kern, or fallback.
        let has_kerx = self.layout.aat.kerx.is_some();
        let has_gsub = !apply_morx && self.layout.ot.gsub().is_some();
        let has_gpos = !disable_gpos && self.layout.ot.gpos().is_some();
        let mut apply_gpos = has_gpos;

        // Prefer GPOS over kerx if GSUB is present;
        // https://github.com/harfbuzz/harfbuzz/issues/3008
        if has_kerx && !(has_gsub && has_gpos) {
            apply_kerx = true;
            apply_gpos = false;
        }

        let needs_kerning = !has_gpos_kern || !apply_gpos;
        if needs_kerning && has_kerx {
            apply_kerx = true;
        }
        if needs_kerning && !apply_kerx && has_kerning(self.layout.aat) {
            apply_kern = self.script_fallback_position;
        }

        let apply_fallback_kern = !(apply_gpos || apply_kerx || apply_kern);
        let zero_marks = self.script_zero_marks
            && (!apply_kerx || apply_gpos)
            && (!apply_kern || !has_machine_kerning(self.layout.aat));

        let has_gpos_mark = apply_gpos && self.ot_map.has_feature(Tag::new(b"mark"));

        let mut adjust_mark_positioning_when_zeroing =
            !apply_gpos && !apply_kerx && (!apply_kern || !has_cross_kerning(self.layout.aat));

        let fallback_mark_positioning =
            adjust_mark_positioning_when_zeroing && self.script_fallback_position;

        // If we're using morx shaping, we cancel mark position adjustment because
        // Apple Color Emoji assumes this will NOT be done when forming emoji sequences;
        // https://github.com/harfbuzz/harfbuzz/issues/2967.
        if apply_morx {
            adjust_mark_positioning_when_zeroing = false;
        }

        // According to Ned, trak is applied by default for "modern fonts", as detected by presence of STAT table.
        // https://github.com/googlefonts/fontations/issues/1492
        let apply_trak = self.layout.apply_trak;

        let mut plan = ShapePlan {
            direction: self.direction,
            script: self.script,
            language: self.language,
            ot_shaper: self.shaper,
            shaper: Shaper::Ot,
            ot_map,
            aat_map,
            data: None,
            user_global_mask,
            frac_mask,
            numr_mask,
            dnom_mask,
            rtlm_mask,
            kern_mask,
            requested_kerning,
            has_frac,
            has_vert,
            has_gpos_mark,
            zero_marks,
            fallback_glyph_classes,
            fallback_mark_positioning,
            adjust_mark_positioning_when_zeroing,
            apply_gpos,
            apply_kern,
            apply_fallback_kern,
            apply_kerx,
            apply_morx,
            apply_trak,
            user_features: features,
        };

        if let Some(func) = self.shaper.create_data {
            plan.data = Some(func(&plan));
        }

        plan
    }
}

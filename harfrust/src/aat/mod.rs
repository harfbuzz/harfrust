#[cfg(any(feature = "aat", feature = "kern"))]
pub mod common;
#[cfg(feature = "kern")]
pub mod kern;
#[cfg(not(feature = "kern"))]
pub mod kern {
    use crate::buffer::Buffer;
    use crate::plan::ShapePlan;
    use crate::{LayoutData, Scale};

    #[inline(always)]
    pub fn apply(
        plan: &ShapePlan,
        _layout: LayoutData<'_>,
        _scale: Scale,
        _buffer: &mut Buffer,
        #[cfg(feature = "tracing")] _font: &crate::ShaperFont<'_, '_>,
    ) -> Option<()> {
        let _ = (plan.kern_mask, plan.requested_kerning);
        None
    }
}
#[cfg(feature = "aat")]
pub mod kerx;
#[cfg(feature = "aat")]
pub mod layout;
#[cfg(not(feature = "aat"))]
pub mod layout {
    use crate::buffer::Buffer;
    use crate::plan::ShapePlan;
    use crate::{Feature, LayoutData, Scale};

    #[inline(always)]
    pub fn substitute(
        plan: &ShapePlan,
        _layout: LayoutData<'_>,
        _buffer: &mut Buffer,
        _features: &[Feature],
        #[cfg(feature = "tracing")] _font: &crate::ShaperFont<'_, '_>,
    ) {
        let _ = &plan.aat_map;
    }

    #[inline(always)]
    pub fn remove_deleted_glyphs(_buffer: &mut Buffer) {}

    #[inline(always)]
    pub fn position(
        _plan: &ShapePlan,
        _layout: LayoutData<'_>,
        _scale: Scale,
        _buffer: &mut Buffer,
        #[cfg(feature = "tracing")] _font: &crate::ShaperFont<'_, '_>,
    ) {
    }

    #[inline(always)]
    pub fn track(
        _plan: &ShapePlan,
        _layout: LayoutData<'_>,
        _scale: Scale,
        _point_size: Option<f32>,
        _buffer: &mut Buffer,
    ) {
    }
}
#[cfg(feature = "aat")]
pub mod map;
#[cfg(not(feature = "aat"))]
pub mod map {
    use super::AatData;
    use crate::Language;

    #[derive(Default)]
    pub struct AatMap(());

    #[derive(Default)]
    pub struct AatMapBuilder(());

    impl AatMapBuilder {
        #[inline(always)]
        pub fn new(_language: Option<&Language>) -> Self {
            Self(())
        }

        #[inline(always)]
        #[allow(clippy::unused_self)]
        pub fn compile(&mut self, _aat: &AatData, _map: &mut AatMap) {}
    }
}
#[cfg(feature = "aat")]
pub mod morx;
#[cfg(feature = "aat")]
pub mod trak;

#[cfg(any(feature = "aat", feature = "kern"))]
use crate::aat::common::SafeToBreakAccel;
#[cfg(feature = "kern")]
use crate::aat::kern::KernSubtableCache;
#[cfg(feature = "aat")]
use crate::aat::kerx::KerxSubtableCache;
#[cfg(feature = "aat")]
use crate::aat::morx::{MorphSubtableCache, MorphSubtableDescriptor};
#[cfg(any(feature = "aat", feature = "kern"))]
use crate::budget::Budget;
#[cfg(any(feature = "aat", feature = "kern"))]
use crate::once::Once;
use crate::ot::OtCache;
#[cfg(any(feature = "aat", feature = "kern"))]
use alloc::boxed::Box;
use alloc::sync::Arc;
#[cfg(any(feature = "aat", feature = "kern"))]
use alloc::vec::Vec;
use read_fonts::model::Tables;
#[cfg(feature = "kern")]
use read_fonts::tables::kern::Kern;
#[cfg(feature = "aat")]
use read_fonts::tables::{
    ankr::Ankr, feat::Feat, kerx::Kerx, ltag::Ltag, mort::Mort, morx::Morx, trak::Trak,
};
#[cfg(any(feature = "aat", feature = "kern"))]
use read_fonts::TableProvider;
#[cfg(any(feature = "aat", feature = "kern"))]
use yoke::{Yoke, Yokeable};

/// Font-wide AAT tables and accelerators initialized on first use.
pub struct AatCache {
    // Keep uninitialized caches small, including in fonts without AAT tables.
    #[cfg(feature = "aat")]
    morx: Once<Box<Yoke<MorphTableCache<'static>, Arc<Tables>>>>,
    #[cfg(feature = "aat")]
    mort: Once<Box<Yoke<MorphTableCache<'static>, Arc<Tables>>>>,
    #[cfg(feature = "kern")]
    kern: Once<Box<Yoke<KernTableCache<'static>, Arc<Tables>>>>,
    #[cfg(feature = "aat")]
    kerx: Once<Box<Yoke<KerxTableCache<'static>, Arc<Tables>>>>,
    #[cfg(any(feature = "aat", feature = "kern"))]
    tables: Option<Yoke<CachedAatTables<'static>, Arc<Tables>>>,
    /// The allowance shared by the accelerators above, as the layout
    /// lookups share theirs.
    #[cfg(any(feature = "aat", feature = "kern"))]
    budget: Budget,
}

impl AatCache {
    #[cfg_attr(
        not(any(feature = "aat", feature = "kern")),
        allow(clippy::unused_self)
    )]
    #[inline]
    pub(crate) fn tables(&self) -> &CachedAatTables<'_> {
        #[cfg(any(feature = "aat", feature = "kern"))]
        {
            self.tables.as_ref().map_or(&EMPTY_AAT_TABLES, Yoke::get)
        }
        #[cfg(not(any(feature = "aat", feature = "kern")))]
        {
            &EMPTY_AAT_TABLES
        }
    }

    #[inline]
    pub(crate) fn has_trak(tables: &Tables) -> bool {
        #[cfg(feature = "aat")]
        {
            tables.trak_data().is_some() && tables.stat_data().is_some()
        }
        #[cfg(not(feature = "aat"))]
        {
            let _ = tables;
            false
        }
    }

    pub fn new(tables: Option<Arc<Tables>>, ot_cache: &OtCache) -> Self {
        #[cfg(feature = "aat")]
        let active_gdef_len = if ot_cache.has_gdef {
            ot_cache.gdef_len
        } else {
            0
        };
        #[cfg(feature = "aat")]
        let gsub_len = ot_cache.gsub_len;
        #[cfg(not(feature = "aat"))]
        let _ = (ot_cache.has_gdef, ot_cache.gsub_len, ot_cache.gdef_len);
        #[cfg(not(any(feature = "aat", feature = "kern")))]
        let _ = tables;

        #[cfg(any(feature = "aat", feature = "kern"))]
        let bytes = tables.as_deref().map_or(0, |tables| {
            let mut bytes = 0usize;
            #[cfg(feature = "aat")]
            for data in [tables.morx_data(), tables.mort_data(), tables.kerx_data()]
                .into_iter()
                .flatten()
            {
                bytes = bytes.saturating_add(data.len());
            }
            #[cfg(feature = "kern")]
            if let Some(data) = tables.kern_data() {
                bytes = bytes.saturating_add(data.len());
            }
            bytes
        });

        Self {
            #[cfg(feature = "aat")]
            morx: Once::new(),
            #[cfg(feature = "aat")]
            mort: Once::new(),
            #[cfg(feature = "kern")]
            kern: Once::new(),
            #[cfg(feature = "aat")]
            kerx: Once::new(),
            #[cfg(any(feature = "aat", feature = "kern"))]
            tables: tables.map(|tables| {
                Yoke::attach_to_cart(tables, |tables| {
                    CachedAatTables::new(
                        tables,
                        #[cfg(feature = "aat")]
                        gsub_len,
                        #[cfg(feature = "aat")]
                        active_gdef_len,
                    )
                })
            }),
            #[cfg(any(feature = "aat", feature = "kern"))]
            budget: Budget::for_table_bytes(bytes),
        }
    }
}

/// The AAT tables, parsed once and kept with the font tables.
#[cfg_attr(any(feature = "aat", feature = "kern"), derive(Yokeable))]
pub struct CachedAatTables<'a> {
    #[cfg(feature = "aat")]
    pub morx: Option<Morx<'a>>,
    #[cfg(feature = "aat")]
    pub mort: Option<Mort<'a>>,
    #[cfg(feature = "aat")]
    pub ankr: Option<Ankr<'a>>,
    #[cfg(feature = "kern")]
    pub kern: Option<Kern<'a>>,
    #[cfg(feature = "aat")]
    pub kerx: Option<Kerx<'a>>,
    #[cfg(feature = "aat")]
    pub trak: Option<Trak<'a>>,
    #[cfg(feature = "aat")]
    pub feat: Option<Feat<'a>>,
    #[cfg(feature = "aat")]
    pub ltag: Option<Ltag<'a>>,
    #[cfg(feature = "aat")]
    pub language_selectors: Vec<u16>,
    #[cfg(any(feature = "aat", feature = "kern"))]
    num_glyphs: u32,
    #[cfg(not(any(feature = "aat", feature = "kern")))]
    _marker: core::marker::PhantomData<&'a ()>,
}

#[cfg_attr(
    not(any(feature = "aat", feature = "kern")),
    allow(clippy::elidable_lifetime_names)
)]
impl<'a> CachedAatTables<'a> {
    const EMPTY: Self = Self {
        #[cfg(feature = "aat")]
        morx: None,
        #[cfg(feature = "aat")]
        mort: None,
        #[cfg(feature = "aat")]
        ankr: None,
        #[cfg(feature = "kern")]
        kern: None,
        #[cfg(feature = "aat")]
        kerx: None,
        #[cfg(feature = "aat")]
        trak: None,
        #[cfg(feature = "aat")]
        feat: None,
        #[cfg(feature = "aat")]
        ltag: None,
        #[cfg(feature = "aat")]
        language_selectors: Vec::new(),
        #[cfg(any(feature = "aat", feature = "kern"))]
        num_glyphs: 0,
        #[cfg(not(any(feature = "aat", feature = "kern")))]
        _marker: core::marker::PhantomData,
    };

    #[cfg(any(feature = "aat", feature = "kern"))]
    fn new(
        tables: &'a Tables,
        #[cfg(feature = "aat")] gsub_len: u32,
        #[cfg(feature = "aat")] gdef_len: u32,
    ) -> Self {
        #[cfg(feature = "aat")]
        let morx = tables.morx().ok().filter(|morx| {
            let morx_len = morx.offset_data().len() as u32;
            !is_morx_blocklisted(morx_len, gsub_len, gdef_len)
                && is_within_subtable_limit(
                    morx.chains()
                        .iter()
                        .take(morx.n_chains() as usize)
                        .flatten()
                        .map(|chain| chain.n_subtables()),
                )
        });
        #[cfg(feature = "aat")]
        let mort = tables.mort().ok().filter(|mort| {
            is_within_subtable_limit(
                mort.chains()
                    .iter()
                    .take(mort.n_chains() as usize)
                    .flatten()
                    .map(|chain| u32::from(chain.n_subtables())),
            )
        });
        #[cfg(feature = "kern")]
        let kern = tables.kern().ok().filter(|kern| {
            is_within_subtable_limit(core::iter::once(match kern {
                Kern::Ot(kern) => u32::from(kern.n_tables()),
                Kern::Aat(kern) => kern.n_tables(),
            }))
        });
        #[cfg(feature = "aat")]
        let kerx = tables
            .kerx()
            .ok()
            .filter(|kerx| is_within_subtable_limit(core::iter::once(kerx.n_tables())));
        #[cfg(feature = "aat")]
        let ltag = tables.ltag().ok();
        #[cfg(feature = "aat")]
        let language_selectors = if ltag.is_some() {
            morx::language_selectors(morx.as_ref(), mort.as_ref())
        } else {
            Vec::new()
        };
        Self {
            #[cfg(feature = "aat")]
            morx,
            #[cfg(feature = "aat")]
            mort,
            #[cfg(feature = "aat")]
            ankr: tables.ankr().ok(),
            #[cfg(feature = "kern")]
            kern,
            #[cfg(feature = "aat")]
            kerx,
            #[cfg(feature = "aat")]
            trak: tables.trak().ok(),
            #[cfg(feature = "aat")]
            feat: tables.feat().ok(),
            #[cfg(feature = "aat")]
            ltag,
            #[cfg(feature = "aat")]
            language_selectors,
            num_glyphs: tables
                .selected_maxp()
                .map(|maxp| maxp.num_glyphs())
                .unwrap_or_default(),
        }
    }

    #[cfg_attr(not(feature = "aat"), allow(clippy::unused_self))]
    #[inline]
    pub(crate) fn has_morx(&self) -> bool {
        #[cfg(feature = "aat")]
        {
            self.morx.is_some() || self.mort.is_some()
        }
        #[cfg(not(feature = "aat"))]
        {
            false
        }
    }

    #[cfg_attr(not(feature = "aat"), allow(clippy::unused_self))]
    #[inline]
    pub(crate) fn has_kerx(&self) -> bool {
        #[cfg(feature = "aat")]
        {
            self.kerx.is_some()
        }
        #[cfg(not(feature = "aat"))]
        {
            false
        }
    }

    #[cfg_attr(not(feature = "kern"), allow(clippy::unused_self))]
    #[inline]
    pub(crate) fn has_kerning(&self) -> bool {
        #[cfg(feature = "kern")]
        {
            self.kern.is_some()
        }
        #[cfg(not(feature = "kern"))]
        {
            false
        }
    }

    #[cfg_attr(not(feature = "kern"), allow(clippy::unused_self))]
    #[inline]
    pub(crate) fn has_machine_kerning(&self) -> bool {
        #[cfg(feature = "kern")]
        {
            match self.kern {
                Some(ref kern) => kern
                    .subtables()
                    .filter_map(Result::ok)
                    .any(|s| s.is_state_machine()),
                None => false,
            }
        }
        #[cfg(not(feature = "kern"))]
        {
            false
        }
    }

    #[cfg_attr(not(feature = "kern"), allow(clippy::unused_self))]
    #[inline]
    pub(crate) fn has_cross_kerning(&self) -> bool {
        #[cfg(feature = "kern")]
        {
            match self.kern {
                Some(ref kern) => kern
                    .subtables()
                    .filter_map(Result::ok)
                    .any(|s| s.is_cross_stream()),
                None => false,
            }
        }
        #[cfg(not(feature = "kern"))]
        {
            false
        }
    }

    #[cfg_attr(not(feature = "aat"), allow(clippy::unused_self))]
    #[inline]
    pub(crate) fn select_language(&self, language: Option<&crate::Language>) -> Option<u16> {
        #[cfg(feature = "aat")]
        {
            self.ltag
                .as_ref()
                .and_then(|ltag| morx::select_language(ltag, &self.language_selectors, language))
        }
        #[cfg(not(feature = "aat"))]
        {
            let _ = language;
            None
        }
    }
}

/// The subtables of a `morx` or `mort` table, parsed, with their
/// accelerators.
#[cfg(feature = "aat")]
#[derive(Default, Yokeable)]
pub(crate) struct MorphTableCache<'a> {
    safe_to_break: SafeToBreakAccel,
    subtables: Vec<MorphSubtableCache<'a>>,
    descriptors: Vec<MorphSubtableDescriptor>,
}

#[cfg(feature = "aat")]
impl<'a> MorphTableCache<'a> {
    fn new_morx(morx: &Morx<'a>, num_glyphs: u32, budget: &Budget) -> Self {
        let mut cache = Self::default();
        // The arrays run to the end of their data whatever the counts say, so
        // stop at the declared counts, which are what `MAX_SUBTABLES` limits.
        let n_chains = morx.n_chains() as usize;
        for (chain_index, chain) in morx.chains().iter().take(n_chains).enumerate() {
            let Ok(chain) = chain else {
                continue;
            };
            let n_subtables = chain.n_subtables() as usize;
            for subtable in chain.subtables().iter().take(n_subtables) {
                let Ok(subtable) = subtable else {
                    continue;
                };
                let entry =
                    MorphSubtableCache::new_morx(&subtable, num_glyphs, &mut cache.safe_to_break);
                // Past the allowance, the remaining subtables stay skipped,
                // as exhausted layout lookups do.
                if budget.alloc::<u8>(entry.retained_bytes()).is_err() {
                    return cache;
                }
                cache
                    .descriptors
                    .push(MorphSubtableCache::descriptor_morx(chain_index, &subtable));
                cache.subtables.push(entry);
            }
        }
        cache
    }

    fn new_mort(mort: &Mort<'a>, num_glyphs: u32, budget: &Budget) -> Self {
        let mut cache = Self::default();
        // As for `morx`, stop at the declared counts.
        let n_chains = mort.n_chains() as usize;
        for (chain_index, chain) in mort.chains().iter().take(n_chains).enumerate() {
            let Ok(chain) = chain else {
                continue;
            };
            let n_subtables = usize::from(chain.n_subtables());
            for subtable in chain.subtables().iter().take(n_subtables) {
                let Ok(subtable) = subtable else {
                    continue;
                };
                let entry =
                    MorphSubtableCache::new_mort(&subtable, num_glyphs, &mut cache.safe_to_break);
                if budget.alloc::<u8>(entry.retained_bytes()).is_err() {
                    return cache;
                }
                cache
                    .descriptors
                    .push(MorphSubtableCache::descriptor_mort(chain_index, &subtable));
                cache.subtables.push(entry);
            }
        }
        cache
    }
}

/// The subtables of a `kern` table, parsed, with their accelerators.
#[cfg(feature = "kern")]
#[derive(Default, Yokeable)]
pub(crate) struct KernTableCache<'a> {
    safe_to_break: SafeToBreakAccel,
    subtables: Vec<KernSubtableCache<'a>>,
}

#[cfg(feature = "kern")]
impl<'a> KernTableCache<'a> {
    fn new(kern: &Kern<'a>, num_glyphs: u32, budget: &Budget) -> Self {
        let mut cache = Self::default();
        for subtable in kern.subtables() {
            let Ok(subtable) = subtable else {
                continue;
            };
            let entry = KernSubtableCache::new(&subtable, num_glyphs, &mut cache.safe_to_break);
            if budget.alloc::<u8>(entry.retained_bytes()).is_err() {
                break;
            }
            cache.subtables.push(entry);
        }
        cache
    }
}

/// The subtables of a `kerx` table, parsed, with their accelerators.
#[cfg(feature = "aat")]
#[derive(Default, Yokeable)]
pub(crate) struct KerxTableCache<'a> {
    safe_to_break: SafeToBreakAccel,
    subtables: Vec<KerxSubtableCache<'a>>,
}

#[cfg(feature = "aat")]
impl<'a> KerxTableCache<'a> {
    fn new(kerx: &Kerx<'a>, num_glyphs: u32, budget: &Budget) -> Self {
        let mut cache = Self::default();
        // As for `morx`, stop at the declared count.
        for subtable in kerx.subtables().iter().take(kerx.n_tables() as usize) {
            let Ok(subtable) = subtable else {
                continue;
            };
            let entry = KerxSubtableCache::new(&subtable, num_glyphs, &mut cache.safe_to_break);
            if budget.alloc::<u8>(entry.retained_bytes()).is_err() {
                break;
            }
            cache.subtables.push(entry);
        }
        cache
    }
}

/// The AAT tables of a font, and its accelerators.
#[derive(Clone)]
pub struct AatData<'a> {
    #[cfg(any(feature = "aat", feature = "kern"))]
    cache: Option<&'a AatCache>,
    #[cfg(any(feature = "aat", feature = "kern"))]
    tables: &'a CachedAatTables<'a>,
    #[cfg(not(any(feature = "aat", feature = "kern")))]
    _marker: core::marker::PhantomData<&'a ()>,
}

impl<'a> core::ops::Deref for AatData<'a> {
    type Target = CachedAatTables<'a>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        #[cfg(any(feature = "aat", feature = "kern"))]
        {
            self.tables
        }
        #[cfg(not(any(feature = "aat", feature = "kern")))]
        {
            &EMPTY_AAT_TABLES
        }
    }
}

/// The most subtables a `kern`, `kerx`, `mort` or `morx` table may have, as
/// in HarfBuzz (`HB_AAT_MAX_SUBTABLES`). A table that declares more is
/// ignored. Each applied subtable walks the whole buffer and its accelerator
/// keeps glyph sets, so this bounds both.
#[cfg(any(feature = "aat", feature = "kern"))]
const MAX_SUBTABLES: u32 = 1024;

/// Whether the subtable counts of a table's chains (or the table's single
/// subtable count) add up to at most `MAX_SUBTABLES`.
#[cfg(any(feature = "aat", feature = "kern"))]
fn is_within_subtable_limit(counts: impl Iterator<Item = u32>) -> bool {
    let mut total = 0u32;
    for count in counts {
        total = total.saturating_add(count);
        if total > MAX_SUBTABLES {
            return false;
        }
    }
    true
}

#[cfg(feature = "aat")]
use crate::algs::HB_CODEPOINT_ENCODE3 as encode3;

/// Blocklist specific broken morx tables identified by the combination of
/// morx, GSUB, and GDEF table lengths.
#[cfg(feature = "aat")]
fn is_morx_blocklisted(morx_len: u32, gsub_len: u32, gdef_len: u32) -> bool {
    const BLOCKLIST: &[u64] = &[
        // AALMAGHRIBI.ttf — https://github.com/harfbuzz/harfbuzz/issues/4108
        encode3(19892, 2794, 340),
    ];
    let key = encode3(morx_len, gsub_len, gdef_len);
    BLOCKLIST.contains(&key)
}

pub(crate) static EMPTY_AAT_TABLES: CachedAatTables<'static> = CachedAatTables::EMPTY;

pub(crate) static EMPTY_AAT_DATA: AatData<'static> = AatData {
    #[cfg(any(feature = "aat", feature = "kern"))]
    cache: None,
    #[cfg(any(feature = "aat", feature = "kern"))]
    tables: &EMPTY_AAT_TABLES,
    #[cfg(not(any(feature = "aat", feature = "kern")))]
    _marker: core::marker::PhantomData,
};

impl<'a> AatData<'a> {
    #[inline]
    pub fn new(cache: &'a AatCache) -> Self {
        #[cfg(any(feature = "aat", feature = "kern"))]
        {
            Self {
                cache: Some(cache),
                tables: cache.tables(),
            }
        }
        #[cfg(not(any(feature = "aat", feature = "kern")))]
        {
            let _ = cache;
            Self {
                _marker: core::marker::PhantomData,
            }
        }
    }

    // Access accelerators only when applying the corresponding table, so
    // planning can select GPOS or a preferred AAT table without building them.
    // The accelerators borrow the parsed tables, so each is projected from
    // the yoke that holds them.
    #[cfg(feature = "aat")]
    pub(crate) fn morx_cache(&self) -> Option<&'a MorphTableCache<'a>> {
        self.morx.as_ref()?;
        let cache = self.cache?;
        let tables = cache.tables.as_ref()?;
        let yoke = cache.morx.get_or_init(|| {
            Box::new(tables.map_project_cloned(|tables, _| {
                tables
                    .morx
                    .as_ref()
                    .map(|morx| MorphTableCache::new_morx(morx, tables.num_glyphs, &cache.budget))
                    .unwrap_or_default()
            }))
        });
        Some(yoke.get())
    }

    #[cfg(feature = "aat")]
    pub(crate) fn mort_cache(&self) -> Option<&'a MorphTableCache<'a>> {
        self.mort.as_ref()?;
        let cache = self.cache?;
        let tables = cache.tables.as_ref()?;
        let yoke = cache.mort.get_or_init(|| {
            Box::new(tables.map_project_cloned(|tables, _| {
                tables
                    .mort
                    .as_ref()
                    .map(|mort| MorphTableCache::new_mort(mort, tables.num_glyphs, &cache.budget))
                    .unwrap_or_default()
            }))
        });
        Some(yoke.get())
    }

    #[cfg(feature = "kern")]
    pub(crate) fn kern_cache(&self) -> Option<&'a KernTableCache<'a>> {
        self.kern.as_ref()?;
        let cache = self.cache?;
        let tables = cache.tables.as_ref()?;
        let yoke = cache.kern.get_or_init(|| {
            Box::new(tables.map_project_cloned(|tables, _| {
                tables
                    .kern
                    .as_ref()
                    .map(|kern| KernTableCache::new(kern, tables.num_glyphs, &cache.budget))
                    .unwrap_or_default()
            }))
        });
        Some(yoke.get())
    }

    #[cfg(feature = "aat")]
    pub(crate) fn kerx_cache(&self) -> Option<&'a KerxTableCache<'a>> {
        self.kerx.as_ref()?;
        let cache = self.cache?;
        let tables = cache.tables.as_ref()?;
        let yoke = cache.kerx.get_or_init(|| {
            Box::new(tables.map_project_cloned(|tables, _| {
                tables
                    .kerx
                    .as_ref()
                    .map(|kerx| KerxTableCache::new(kerx, tables.num_glyphs, &cache.budget))
                    .unwrap_or_default()
            }))
        });
        Some(yoke.get())
    }
}

#[cfg(all(test, feature = "std", feature = "aat", feature = "kern"))]
mod tests {
    use super::*;
    use crate::{
        font::Font, shape, Buffer, SerializeFlags, ShapeOptions, ShapePlan, ShaperFont, Tag,
    };
    use alloc::sync::Arc;
    use read_fonts::{
        model::{Blob, TableFunction},
        FontData, FontRead, FontRef,
    };

    fn initialized(cache: &AatCache) -> [bool; 4] {
        [
            cache.morx.get().is_some(),
            cache.mort.get().is_some(),
            cache.kern.get().is_some(),
            cache.kerx.get().is_some(),
        ]
    }

    fn shape_text(shaper: &ShaperFont<'_, '_>, text: &str, plan: &ShapePlan) -> Buffer {
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        shape(shaper, &mut buffer, ShapeOptions::new().plan(Some(plan))).unwrap();
        buffer
    }

    fn plan_for_text(font: &Font, text: &str) -> ShapePlan {
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        ShapePlan::new(font, buffer.direction(), buffer.script(), None, &[])
    }

    #[test]
    fn advancing_kerning_transitions_preserve_the_budget() {
        let kern = include_bytes!("../../tests/fonts/in-house/kern-format1.ttf").as_slice();
        let kerx = include_bytes!("../../tests/fonts/rb_custom/kerx-stream-20.ttf").as_slice();
        // Allow for marking unsafe breaks and, in kerx, reading the action
        // values. All transitions in these two runs advance.
        for (bytes, budget) in [(kern, 2), (kerx, 8)] {
            let font = Font::new(bytes.to_vec(), 0).unwrap();
            let shaper = ShaperFont::new(&font);
            let plan = plan_for_text(&font, "ab");
            let mut buffer = Buffer::new();
            // Glyph 0 takes the start-state fast path. Glyphs 1 and 2
            // exercise the ordinary transitions and their kerning actions.
            buffer.push_codepoints(&[0, 0, 1, 2]);
            buffer.set_direction(crate::Direction::LeftToRight);
            buffer.clear_positions();
            for glyph in buffer.glyph_infos_mut() {
                glyph.mask = plan.kern_mask;
            }
            buffer.max_ops = budget;
            if plan.apply_kerx {
                layout::position(
                    &plan,
                    shaper.layout(),
                    shaper.scale(),
                    &mut buffer,
                    #[cfg(feature = "tracing")]
                    &shaper,
                );
            } else {
                assert!(plan.apply_kern);
                kern::apply(
                    &plan,
                    shaper.layout(),
                    shaper.scale(),
                    &mut buffer,
                    #[cfg(feature = "tracing")]
                    &shaper,
                )
                .unwrap();
            }
            assert!(buffer.successful);
            assert_eq!(buffer.max_ops, 0);
            assert!(buffer.glyph_positions().iter().any(|p| p.x_advance != 0));
        }
    }

    #[test]
    fn gpos_kerning_leaves_legacy_kern_cache_uninitialized() {
        let font = Font::new(
            include_bytes!("../../tests/fonts/rb_custom/PT_Sans-Caption-Web-Regular.ttf").to_vec(),
            0,
        )
        .unwrap();
        let shaper = ShaperFont::new(&font);
        let aat = shaper.layout().aat;
        let cache = aat.cache.unwrap();
        assert!(aat.kern.is_some());
        assert_eq!(initialized(cache), [false; 4]);

        let plan = plan_for_text(&font, "AV");
        assert!(plan.apply_gpos);
        assert!(!plan.apply_kern);
        assert_eq!(initialized(cache), [false; 4]);
        let _ = shape_text(&shaper, "AV", &plan);
        assert_eq!(initialized(cache), [false; 4]);
    }

    #[test]
    fn aat_caches_initialize_on_first_shape_and_are_shared() {
        let cases: &[(&[u8], &str, usize)] = &[
            (
                include_bytes!("../../tests/fonts/in-house/MORXTwentyeight.ttf"),
                "AxEyDyy",
                0,
            ),
            (
                include_bytes!("../../tests/fonts/text-rendering-tests/TestAATMort.ttf"),
                "ABCEFGX",
                1,
            ),
            (
                include_bytes!("../../tests/fonts/text-rendering-tests/TestKERNOne.otf"),
                "uTuT",
                2,
            ),
        ];
        for &(bytes, text, cache_index) in cases {
            let font = Font::new(bytes.to_vec(), 0).unwrap();
            let shaper = ShaperFont::new(&font);
            let aat = shaper.layout().aat;
            let cache = aat.cache.unwrap();
            assert_eq!(initialized(cache), [false; 4]);
            let plan = plan_for_text(&font, text);
            assert_eq!(initialized(cache), [false; 4]);

            let first = shape_text(&shaper, text, &plan);
            let mut expected = [false; 4];
            expected[cache_index] = true;
            assert_eq!(initialized(cache), expected);

            let instance = font.instance_builder().build();
            let second_shaper = ShaperFont::new(&instance);
            assert!(core::ptr::eq(
                cache,
                second_shaper.layout().aat.cache.unwrap()
            ));
            let second = shape_text(&second_shaper, text, &plan);
            assert_eq!(
                first.serialize(Some(&shaper), SerializeFlags::GLYPH_FLAGS),
                second.serialize(Some(&second_shaper), SerializeFlags::GLYPH_FLAGS)
            );
            assert_eq!(initialized(cache), expected);
        }
    }

    #[test]
    fn kerx_cache_initializes_without_legacy_kern_cache() {
        let bytes = include_bytes!("../../tests/fonts/text-rendering-tests/TestKERNOne.otf");
        let source = FontRef::new(bytes).unwrap();
        let source_font = Font::new(bytes.to_vec(), 0).unwrap();
        let charmap = source_font.charmap();
        let left = charmap.map_unicode('u' as u32).unwrap().to_u32() as u16;
        let right = charmap.map_unicode('T' as u32).unwrap().to_u32() as u16;
        // A format-0 kerx subtable with one horizontal pair adjustment of -100.
        #[rustfmt::skip]
        let mut kerx = vec![
            0, 2, 0, 0, // version 2, padding
            0, 0, 0, 1, // nTables
            0, 0, 0, 34, // subtable length
            0, 0, 0, 0, // coverage: horizontal, format 0
            0, 0, 0, 0, // tupleCount
            0, 0, 0, 1, // nPairs
            0, 0, 0, 6, // searchRange
            0, 0, 0, 0, // entrySelector
            0, 0, 0, 0, // rangeShift
        ];
        kerx.extend_from_slice(&left.to_be_bytes());
        kerx.extend_from_slice(&right.to_be_bytes());
        kerx.extend_from_slice(&(-100i16).to_be_bytes());
        let tables = TableFunction::new(Arc::new(move |tag| {
            if tag == Tag::new(b"kerx") {
                Some(Blob::from(kerx.clone()))
            } else {
                source
                    .data_for_tag(tag)
                    .map(|data| Blob::from(data.as_bytes().to_vec()))
            }
        }));
        let font = Font::new(tables, 0).unwrap();
        let shaper = ShaperFont::new(&font);
        let aat = shaper.layout().aat;
        let cache = aat.cache.unwrap();
        assert!(aat.kern.is_some());
        assert!(aat.kerx.is_some());
        let plan = plan_for_text(&font, "uT");
        assert!(plan.apply_kerx);
        assert!(!plan.apply_kern);
        assert_eq!(initialized(cache), [false; 4]);

        let buffer = shape_text(&shaper, "uT", &plan);
        assert_eq!(initialized(cache), [false, false, false, true]);
        let positions = buffer.glyph_positions();
        assert_eq!(
            positions[0].x_advance,
            shaper.default_glyph_h_advance(left.into()) - 50
        );
        assert_eq!(
            positions[1].x_advance,
            shaper.default_glyph_h_advance(right.into()) - 50
        );
        assert_eq!(positions[1].x_offset, -50);
    }

    /// A morx table with one insertion subtable that inserts `count` glyphs
    /// of `list`, from `start`, after each of `glyphs`.
    fn insertion_morx(glyphs: [u16; 2], list: &[u16], start: u16, count: u16) -> Vec<u8> {
        let first = glyphs[0].min(glyphs[1]);
        let last = glyphs[0].max(glyphs[1]);
        // A format 8 lookup giving `glyphs` class 4, padded to four bytes.
        let mut classes = vec![8, first, last - first + 1];
        classes.extend((first..=last).map(|gid| if glyphs.contains(&gid) { 4 } else { 1 }));
        classes.resize(classes.len().next_multiple_of(2), 0);
        let states = [0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
        let entries = [0, 0, 0xFFFF, 0xFFFF, 0, count << 5, start, 0xFFFF];
        let class_table = 20;
        let state_array = class_table + 2 * classes.len() as u32;
        let entry_table = state_array + 2 * states.len() as u32;
        let insertion_action = entry_table + 2 * entries.len() as u32;
        let mut body = vec![];
        for value in [5, class_table, state_array, entry_table, insertion_action] {
            body.extend(value.to_be_bytes());
        }
        for value in classes.iter().chain(&states).chain(&entries).chain(list) {
            body.extend(value.to_be_bytes());
        }
        let subtable_len = 12 + body.len() as u32;
        let mut morx = vec![];
        // version 2, one chain of one subtable, an insertion in every direction
        for value in [
            0x0002_0000,
            1,
            1,
            16 + subtable_len,
            0,
            1,
            subtable_len,
            0x2000_0005,
            1,
        ] {
            morx.extend(u32::to_be_bytes(value));
        }
        morx.extend(body);
        morx
    }

    #[test]
    fn morx_insertion_index_past_u16() {
        let bytes = include_bytes!("../../tests/fonts/text-rendering-tests/TestKERNOne.otf");
        let source = FontRef::new(bytes).unwrap();
        let source_font = Font::new(bytes.to_vec(), 0).unwrap();
        let charmap = source_font.charmap();
        let u = charmap.map_unicode('u' as u32).unwrap().to_u32() as u16;
        let t = charmap.map_unicode('T' as u32).unwrap().to_u32() as u16;
        let shape_with = |list: &[u16], start: u16, count: u16| -> Vec<u32> {
            let morx = insertion_morx([u, t], list, start, count);
            let source = source.clone();
            let tables = TableFunction::new(Arc::new(move |tag| {
                if tag == Tag::new(b"morx") {
                    Some(Blob::from(morx.clone()))
                } else {
                    source
                        .data_for_tag(tag)
                        .map(|data| Blob::from(data.as_bytes().to_vec()))
                }
            }));
            let font = Font::new(tables, 0).unwrap();
            let shaper = ShaperFont::new(&font);
            let plan = plan_for_text(&font, "uT");
            let buffer = shape_text(&shaper, "uT", &plan);
            buffer
                .glyph_infos()
                .iter()
                .map(|info| info.glyph_id)
                .collect()
        };
        // 65,536 glyphs, the first different from the rest.
        let mut long = vec![u; 0x1_0000];
        long[0] = t;
        let short = [t, u, u, u];
        assert_eq!(shape_with(&short, 2, 2), [u, u, u, t, u, u].map(u32::from));
        assert_eq!(shape_with(&long, 0xFFFE, 2), shape_with(&short, 2, 2));
        // The third glyph's index is past the end of either list.
        assert_eq!(shape_with(&long, 0xFFFE, 3), shape_with(&short, 2, 3));
    }

    #[test]
    fn kerx_format4_leaves_distant_glyphs_unattached() {
        let bytes = include_bytes!("../../tests/fonts/text-rendering-tests/TestKERNOne.otf");
        let source = FontRef::new(bytes).unwrap();
        let source_font = Font::new(bytes.to_vec(), 0).unwrap();
        let charmap = source_font.charmap();
        let base = charmap.map_unicode('u' as u32).unwrap().to_u32() as u16;
        let attached = charmap.map_unicode('T' as u32).unwrap().to_u32() as u16;
        let mut classes = [(base, 4u16), (attached, 5u16)];
        classes.sort_unstable();
        // A format-4 kerx subtable that marks `base` and attaches every
        // following `attached` glyph to it.
        #[rustfmt::skip]
        let mut kerx = vec![
            0, 2, 0, 0, // version 2, padding
            0, 0, 0, 1, // nTables
            0, 0, 0, 102, // subtable length
            0, 0, 0, 4, // coverage: horizontal, format 4
            0, 0, 0, 0, // tupleCount
            0, 0, 0, 6, // nClasses
            0, 0, 0, 20, // classTableOffset
            0, 0, 0, 40, // stateArrayOffset
            0, 0, 0, 64, // entryTableOffset
            0x80, 0, 0, 82, // flags: control point coordinates, action offset
            0, 6, 0, 4, 0, 2, 0, 0, 0, 0, 0, 0, // lookup format 6, two units
        ];
        for (glyph, class) in classes {
            kerx.extend_from_slice(&glyph.to_be_bytes());
            kerx.extend_from_slice(&class.to_be_bytes());
        }
        #[rustfmt::skip]
        kerx.extend_from_slice(&[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, // state 0: class 4 takes entry 1
            0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, // state 1: class 5 takes entry 2
            0, 0, 0, 0, 0xFF, 0xFF, // entry 0: no action
            0, 1, 0x80, 0, 0xFF, 0xFF, // entry 1: mark, go to state 1
            0, 1, 0, 0, 0, 0, // entry 2: action 0, stay in state 1
            0, 0, 0, 0, 0, 0, 0, 0, // action 0: both points at the origin
        ]);
        let tables = TableFunction::new(Arc::new(move |tag| {
            if tag == Tag::new(b"kerx") {
                Some(Blob::from(kerx.clone()))
            } else {
                source
                    .data_for_tag(tag)
                    .map(|data| Blob::from(data.as_bytes().to_vec()))
            }
        }));
        let font = Font::new(tables, 0).unwrap();
        let shaper = ShaperFont::new(&font);
        let text = format!("u{}", "T".repeat(40000));
        let plan = plan_for_text(&font, &text);
        assert!(plan.apply_kerx);

        let buffer = shape_text(&shaper, &text, &plan);
        let positions = buffer.glyph_positions();
        let base_advance = shaper.default_glyph_h_advance(base.into());
        assert_eq!(positions[1].x_offset, -base_advance);
        assert_ne!(positions[32768].x_offset, 0);
        // 32769 glyphs do not fit the 16-bit attachment chain.
        assert_eq!(positions[32769].x_offset, 0);
    }

    #[test]
    fn concurrent_first_shapes_share_morx_cache() {
        let font = Font::new(
            include_bytes!("../../tests/fonts/in-house/MORXTwentyeight.ttf").to_vec(),
            0,
        )
        .unwrap();
        let shaper = ShaperFont::new(&font);
        let cache = shaper.layout().aat.cache.unwrap();
        let plan = plan_for_text(&font, "AxEyDyy");
        let barrier = std::sync::Barrier::new(4);
        assert_eq!(initialized(cache), [false; 4]);
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let shaper = ShaperFont::new(&font);
                        barrier.wait();
                        let buffer = shape_text(&shaper, "AxEyDyy", &plan);
                        (
                            buffer.serialize(Some(&shaper), SerializeFlags::GLYPH_FLAGS),
                            core::ptr::from_ref(shaper.layout().aat.morx_cache().unwrap()) as usize,
                        )
                    })
                })
                .collect();
            let results: Vec<_> = handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect();
            for result in &results[1..] {
                assert_eq!(results[0].0, result.0);
                assert_eq!(results[0].1, result.1);
            }
        });
        assert_eq!(initialized(cache), [true, false, false, false]);
    }

    #[test]
    fn morx_cache_stops_at_the_preprocessing_allowance() {
        const N_SUBTABLES: usize = 8;
        // A non-contextual subtable whose single format 2 segment maps the
        // whole glyph space to glyph 1: 30 bytes of font, 128 set pages.
        #[rustfmt::skip]
        let subtable = [
            0, 0, 0, 30, // length
            0, 0, 0, 4, // coverage: non-contextual
            0, 0, 0, 1, // subFeatureFlags
            0, 2, 0, 6, 0, 1, // lookup format 2, unitSize, nUnits
            0, 6, 0, 0, 0, 0, // searchRange, entrySelector, rangeShift
            0xFF, 0xFE, 0, 0, 0, 1, // lastGlyph, firstGlyph, value
        ];
        #[rustfmt::skip]
        let mut morx = vec![
            0, 2, 0, 0, // version 2, unused
            0, 0, 0, 1, // nChains
            0, 0, 0, 1, // defaultFlags
        ];
        morx.extend_from_slice(&(16 + 30 * N_SUBTABLES as u32).to_be_bytes()); // chainLength
        morx.extend_from_slice(&[0, 0, 0, 0]); // nFeatureEntries
        morx.extend_from_slice(&(N_SUBTABLES as u32).to_be_bytes()); // nSubtables
        for _ in 0..N_SUBTABLES {
            morx.extend_from_slice(&subtable);
        }
        let morx = Morx::read(FontData::new(&morx)).unwrap();

        let budget = Budget::for_table_bytes(morx.offset_data().len());
        let cache = MorphTableCache::new_morx(&morx, 4, &budget);
        assert_eq!(cache.subtables.len(), N_SUBTABLES);
        let entry_bytes = cache.subtables[0].retained_bytes();
        assert!(entry_bytes > 128 * 80);
        assert!(budget.remaining().1 <= (4 << 20) - N_SUBTABLES * entry_bytes);

        let budget = Budget::new(usize::MAX, 3 * entry_bytes);
        let cache = MorphTableCache::new_morx(&morx, 4, &budget);
        assert_eq!(cache.subtables.len(), 3);
        assert_eq!(cache.descriptors.len(), 3);
        assert_eq!(budget.remaining().1, 0);
    }

    #[test]
    fn morx_cache_stops_at_the_declared_counts() {
        #[rustfmt::skip]
        let subtable = [
            0, 0, 0, 20, // length
            0, 0, 0, 4, // coverage: non-contextual
            0, 0, 0, 1, // subFeatureFlags
            0, 8, 0, 1, 0, 1, 0, 2, // lookup format 8: glyph 1 to glyph 2
        ];
        // One chain is declared, with one subtable. The data holds two
        // chains of two subtables each.
        #[rustfmt::skip]
        let mut morx = vec![
            0, 2, 0, 0, // version 2, unused
            0, 0, 0, 1, // nChains
        ];
        for _ in 0..2 {
            #[rustfmt::skip]
            morx.extend_from_slice(&[
                0, 0, 0, 1, // defaultFlags
                0, 0, 0, 56, // chainLength
                0, 0, 0, 0, // nFeatureEntries
                0, 0, 0, 1, // nSubtables
            ]);
            morx.extend_from_slice(&subtable);
            morx.extend_from_slice(&subtable);
        }
        let morx = Morx::read(FontData::new(&morx)).unwrap();
        let cache = MorphTableCache::new_morx(&morx, 3, &Budget::new(usize::MAX, usize::MAX));
        assert_eq!(cache.subtables.len(), 1);
        assert_eq!(cache.descriptors.len(), 1);
    }

    #[test]
    fn mort_cache_stops_at_the_declared_counts() {
        #[rustfmt::skip]
        let subtable = [
            0, 16, // length
            0, 4, // coverage: non-contextual
            0, 0, 0, 1, // subFeatureFlags
            0, 8, 0, 1, 0, 1, 0, 2, // lookup format 8: glyph 1 to glyph 2
        ];
        // One chain is declared, with one subtable. The data holds two
        // chains of two subtables each.
        #[rustfmt::skip]
        let mut mort = vec![
            0, 1, 0, 0, // version 1, unused
            0, 0, 0, 1, // nChains
        ];
        for _ in 0..2 {
            #[rustfmt::skip]
            mort.extend_from_slice(&[
                0, 0, 0, 1, // defaultFlags
                0, 0, 0, 44, // chainLength
                0, 0, // nFeatureEntries
                0, 1, // nSubtables
            ]);
            mort.extend_from_slice(&subtable);
            mort.extend_from_slice(&subtable);
        }
        let mort = Mort::read(FontData::new(&mort)).unwrap();
        let cache = MorphTableCache::new_mort(&mort, 3, &Budget::new(usize::MAX, usize::MAX));
        assert_eq!(cache.subtables.len(), 1);
        assert_eq!(cache.descriptors.len(), 1);
    }

    #[test]
    fn kerx_cache_stops_at_the_declared_count() {
        #[rustfmt::skip]
        let subtable = [
            0, 0, 0, 34, // length
            0, 0, 0, 0, // coverage: format 0
            0, 0, 0, 0, // tupleCount
            0, 0, 0, 1, // nPairs
            0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, // searchRange, entrySelector, rangeShift
            0, 1, 0, 1, 0xFF, 0xFF, // left, right, value
        ];
        // One subtable is declared. The data holds three.
        #[rustfmt::skip]
        let mut kerx = vec![
            0, 2, 0, 0, // version 2, padding
            0, 0, 0, 1, // nTables
        ];
        for _ in 0..3 {
            kerx.extend_from_slice(&subtable);
        }
        let kerx = Kerx::read(FontData::new(&kerx)).unwrap();
        let cache = KerxTableCache::new(&kerx, 3, &Budget::new(usize::MAX, usize::MAX));
        assert_eq!(cache.subtables.len(), 1);
    }
}

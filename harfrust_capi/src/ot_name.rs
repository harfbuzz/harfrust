//! OpenType localized-name retrieval.
use crate::blob::hr_blob_destroy;
use crate::common::{hr_language_t, language_ref, Page, MAX_LANGUAGE_LEN};
use crate::face::{hr_face_reference_table, hr_face_t};
use crate::object;
use core::ffi::c_uint;
use read_fonts::{
    tables::name::{Name, NameRecord},
    FontData, Offset, TableProvider,
};
use std::borrow::Cow;

#[path = "ot_name_languages.rs"]
mod languages;

/// An OpenType name-table identifier.
pub type hr_ot_name_id_t = c_uint;
/// Predefined OpenType name-table identifiers.
pub type hr_ot_name_id_predefined_t = c_uint;

pub const HR_OT_NAME_ID_COPYRIGHT: hr_ot_name_id_predefined_t = 0;
pub const HR_OT_NAME_ID_FONT_FAMILY: hr_ot_name_id_predefined_t = 1;
pub const HR_OT_NAME_ID_FONT_SUBFAMILY: hr_ot_name_id_predefined_t = 2;
pub const HR_OT_NAME_ID_UNIQUE_ID: hr_ot_name_id_predefined_t = 3;
pub const HR_OT_NAME_ID_FULL_NAME: hr_ot_name_id_predefined_t = 4;
pub const HR_OT_NAME_ID_VERSION_STRING: hr_ot_name_id_predefined_t = 5;
pub const HR_OT_NAME_ID_POSTSCRIPT_NAME: hr_ot_name_id_predefined_t = 6;
pub const HR_OT_NAME_ID_TRADEMARK: hr_ot_name_id_predefined_t = 7;
pub const HR_OT_NAME_ID_MANUFACTURER: hr_ot_name_id_predefined_t = 8;
pub const HR_OT_NAME_ID_DESIGNER: hr_ot_name_id_predefined_t = 9;
pub const HR_OT_NAME_ID_DESCRIPTION: hr_ot_name_id_predefined_t = 10;
pub const HR_OT_NAME_ID_VENDOR_URL: hr_ot_name_id_predefined_t = 11;
pub const HR_OT_NAME_ID_DESIGNER_URL: hr_ot_name_id_predefined_t = 12;
pub const HR_OT_NAME_ID_LICENSE: hr_ot_name_id_predefined_t = 13;
pub const HR_OT_NAME_ID_LICENSE_URL: hr_ot_name_id_predefined_t = 14;
pub const HR_OT_NAME_ID_TYPOGRAPHIC_FAMILY: hr_ot_name_id_predefined_t = 16;
pub const HR_OT_NAME_ID_TYPOGRAPHIC_SUBFAMILY: hr_ot_name_id_predefined_t = 17;
pub const HR_OT_NAME_ID_MAC_FULL_NAME: hr_ot_name_id_predefined_t = 18;
pub const HR_OT_NAME_ID_SAMPLE_TEXT: hr_ot_name_id_predefined_t = 19;
pub const HR_OT_NAME_ID_CID_FINDFONT_NAME: hr_ot_name_id_predefined_t = 20;
pub const HR_OT_NAME_ID_WWS_FAMILY: hr_ot_name_id_predefined_t = 21;
pub const HR_OT_NAME_ID_WWS_SUBFAMILY: hr_ot_name_id_predefined_t = 22;
pub const HR_OT_NAME_ID_LIGHT_BACKGROUND: hr_ot_name_id_predefined_t = 23;
pub const HR_OT_NAME_ID_DARK_BACKGROUND: hr_ot_name_id_predefined_t = 24;
pub const HR_OT_NAME_ID_VARIATIONS_PS_PREFIX: hr_ot_name_id_predefined_t = 25;
pub const HR_OT_NAME_ID_INVALID: hr_ot_name_id_predefined_t = 0xFFFF;

fn platform_language(ltag: &[u8], record: &NameRecord) -> Option<Cow<'static, str>> {
    let code = record.language_id();
    let map = match record.platform_id() {
        3 => languages::MS_LANGUAGES,
        1 => languages::MAC_LANGUAGES,
        0 => {
            // Unicode-platform name records use Apple's ltag table.
            let data = FontData::new(ltag);
            if data.read_at::<u32>(0).ok()? != 1 || code as u32 >= data.read_at::<u32>(8).ok()? {
                return None;
            }
            let start = data.read_at::<u16>(12 + code as usize * 4).ok()? as usize;
            // Read the same prefix as hr_language_from_string.
            let len =
                (data.read_at::<u16>(14 + code as usize * 4).ok()? as usize).min(MAX_LANGUAGE_LEN);
            let tag = core::str::from_utf8(data.as_bytes().get(start..start + len)?).ok()?;
            return Some(Cow::Owned(tag.to_ascii_lowercase()));
        }
        _ => return None,
    };
    // Static platform language tables are already lowercase.
    map.binary_search_by_key(&code, |entry| entry.0)
        .ok()
        .map(|index| Cow::Borrowed(map[index].1))
}

fn score(record: &NameRecord) -> Option<u8> {
    Some(match (record.platform_id(), record.encoding_id()) {
        (3, 10) => 0,
        (0, 6) => 1,
        (0, 4) => 2,
        (3, 1) => 3,
        (0, 3) => 4,
        (0, 2) => 5,
        (0, 1) => 6,
        (0, 0) => 7,
        (3, 0) => 8,
        (1, 0) => 10,
        _ => return None,
    })
}

/// The usable records of a face's `name` table, sorted by name ID, language,
/// encoding score and record order, so that a query is a binary search rather
/// than a walk over every record. A table can hold 65535 records, and the
/// font also chooses how many names its other tables send a caller to fetch,
/// so a scan per query would make listing a font's names quadratic in its size.
pub(crate) struct NameIndex(Box<[NameEntry]>);

/// Ordered by its fields, in the order they are declared.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct NameEntry {
    name_id: u16,
    /// The record's BCP 47 language, in ASCII lowercase.
    language: Cow<'static, str>,
    score: u8,
    /// The record's position in the table.
    index: u16,
}

impl NameIndex {
    fn new(table: &Name, ltag: &[u8]) -> Self {
        let mut entries: Vec<_> = table
            .name_record()
            .iter()
            .zip(0..=u16::MAX)
            .filter_map(|(record, index)| {
                let score = score(record)?;
                let language = platform_language(ltag, record)?;
                Some(NameEntry {
                    name_id: record.name_id().to_u16(),
                    language,
                    score,
                    index,
                })
            })
            .collect();
        entries.sort_unstable();
        // Keep only the best (lowest score, earliest index) record for each
        // (name_id, language) pair, matching HarfBuzz's name accelerator.
        entries.dedup_by(|a, b| a.name_id == b.name_id && a.language == b.language);
        Self(entries.into_boxed_slice())
    }

    /// The best record for a name in exactly this lowercase language: the one
    /// with the best encoding, and of those the first in the table.
    fn find(&self, name_id: u16, language: &str) -> Option<&NameEntry> {
        let at = self
            .0
            .partition_point(|entry| (entry.name_id, &*entry.language) < (name_id, language));
        self.0
            .get(at)
            .filter(|entry| entry.name_id == name_id && &*entry.language == language)
    }

    fn select<'a>(
        &self,
        table: &Name<'a>,
        name_id: hr_ot_name_id_t,
        requested: &str,
    ) -> Option<(u8, &'a [u8])> {
        let name_id = u16::try_from(name_id).ok()?;
        let requested = if requested.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(requested.to_ascii_lowercase())
        } else {
            Cow::Borrowed(requested)
        };
        // Prefer an exact language, then the best encoding, then record order.
        // Failing an exact language, any parent of the requested one will do.
        let entry = self.find(name_id, &requested).or_else(|| {
            requested
                .match_indices('-')
                .filter_map(|(end, _)| self.find(name_id, &requested[..end]))
                .min_by_key(|entry| (entry.score, entry.index))
        })?;
        let record = table.name_record().get(usize::from(entry.index))?;
        let start = record.string_offset().non_null().unwrap_or(0);
        let end = start + record.length() as usize;
        Some((entry.score, table.string_data().as_bytes().get(start..end)?))
    }
}

/// Returns a localized name's full UTF-16 length, excluding the terminator.
///
/// A null language requests English. Exact language matches take precedence
/// over a matching parent language. With nonzero input capacity, copies a
/// complete-codepoint prefix, reserves one unit for a terminating zero, and
/// sets `text_size` to the units written, excluding that zero. With zero
/// capacity or a null count, only returns the required length. A null text
/// array copies no units and sets `text_size` to zero without reading it;
/// the README has the rule for a count and its array.
///
/// # Safety
/// `face` must be live; `language` must be null or interned;
/// `text_size` must be null or writable; `text` must hold the input capacity
/// when non-null.
#[no_mangle]
pub unsafe extern "C" fn hr_ot_name_get_utf16(
    face: *mut hr_face_t,
    name_id: hr_ot_name_id_t,
    language: hr_language_t,
    text_size: *mut c_uint,
    text: *mut u16,
) -> c_uint {
    let raw_face = face;
    // SAFETY: `face` is `NULL`, or live by this function's contract.
    let face = unsafe { object::or_empty(face.cast_const()) };
    // SAFETY: `language` is `NULL` or interned by this function's contract.
    let language = unsafe { language_ref(language) };
    let requested = language.map_or("en", |language| language.as_str());
    let selected = face
        .font()
        .and_then(|font| font.tables().name().ok())
        .and_then(|table| {
            if let Some(index) = face.name_index.get() {
                return index.select(&table, name_id, requested);
            }
            // ltag is outside HarfRust's shaping table cache; fetch it through
            // the face's generic table source so callback faces work too.
            // SAFETY: `raw_face` is `face` as the caller passed it: `NULL`, or
            // live by this function's contract. A face made from table
            // callbacks runs its callback here, while `face` and `table`
            // are borrowed; the README forbids a callback to modify or free
            // the object it is handed.
            let blob = unsafe { hr_face_reference_table(raw_face, u32::from_be_bytes(*b"ltag")) };
            // SAFETY: `blob` is the blob `hr_face_reference_table` just
            // returned, with a reference that is this code's until it is
            // released below, so it is live while `data` is used.
            let data = unsafe { object::or_empty(blob.cast_const()) };
            let index = NameIndex::new(&table, data.bytes());
            // SAFETY: `blob` is live, and the reference released is the one
            // `hr_face_reference_table` handed this code to own. `data` is
            // not used again, and `index` owns its languages rather than
            // borrowing them from the blob.
            unsafe { hr_blob_destroy(blob) };
            // The table callback and the blob's destroy function have
            // returned, so the cell is never held across the caller's code:
            // either may ask this face for a name. Of two indexes built at
            // once, the first is kept.
            face.name_index
                .get_or_init(|| index)
                .select(&table, name_id, requested)
        });
    // SAFETY: `Page::terminated` needs the count null or writable, and, with
    // neither pointer null, set to a number of units the array is writable
    // for, until the page is dropped, which is before this returns. This
    // function's contract has `text_size` null or writable and a non-null
    // `text` hold the capacity it gives on entry, which the README has the
    // caller set before the call.
    let mut page = unsafe { Page::terminated(text_size, text, 0) };
    let (mut total, mut full) = (0, false);
    let mut output = |ch: char| {
        let mut units = [0; 2];
        let units = ch.encode_utf16(&mut units);
        total += units.len() as c_uint;
        // A character is written whole or not at all, and none is once one
        // has not fit.
        if !full && units.len() <= page.room() {
            for unit in units {
                page.push(*unit);
            }
        } else {
            full = true;
        }
    };
    if let Some((encoding, bytes)) = selected {
        if encoding == 10 {
            // HarfBuzz treats Mac Roman name records as ASCII.
            for byte in bytes {
                output(if byte.is_ascii() {
                    *byte as char
                } else {
                    char::REPLACEMENT_CHARACTER
                });
            }
        } else {
            for ch in char::decode_utf16(
                bytes
                    .chunks_exact(2)
                    .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]])),
            ) {
                output(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
            }
        }
    }
    // Dropping the page writes the terminating zero, where there is room for
    // one, and the number of units before it.
    total
}

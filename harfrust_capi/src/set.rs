//! Sets of codepoints and glyph IDs used by layout queries.

use core::ffi::c_void;
use read_fonts::collections::IntSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::OnceLock;

use crate::common::{hr_bool_t, hr_codepoint_t, HR_CODEPOINT_INVALID};
use crate::object::{self, hr_destroy_func_t, hr_user_data_key_t, Empty, Object, ObjectHeader};

/// Unset set value, also used to start iteration.
pub const HR_SET_VALUE_INVALID: hr_codepoint_t = HR_CODEPOINT_INVALID;

pub struct hr_set_t {
    header: ObjectHeader,
    pub(crate) values: IntSet<u32>,
}

static EMPTY_SET: OnceLock<Empty<hr_set_t>> = OnceLock::new();

impl Object for hr_set_t {
    fn header(&self) -> &ObjectHeader {
        &self.header
    }

    fn empty() -> *mut Self {
        EMPTY_SET
            .get_or_init(|| {
                Empty::new(hr_set_t {
                    header: ObjectHeader::immortal(),
                    values: IntSet::empty(),
                })
            })
            .get()
    }
}

impl hr_set_t {
    // INVALID marks the start/end of C iteration. Keep it out of the
    // mathematical set so IntSet can perform all comparisons and set algebra.
    pub(crate) fn invert(&mut self) {
        self.values.invert();
        self.values.remove(HR_SET_VALUE_INVALID);
    }

    fn next(&self, cursor: u32) -> u32 {
        if cursor == HR_SET_VALUE_INVALID {
            self.values.first()
        } else {
            self.values.next_after(cursor)
        }
        .unwrap_or(HR_SET_VALUE_INVALID)
    }

    pub(crate) fn add(&mut self, value: u32) {
        if value != HR_CODEPOINT_INVALID {
            self.values.insert(value);
        }
    }
}

#[no_mangle]
pub extern "C" fn hr_set_create() -> *mut hr_set_t {
    object::create(hr_set_t {
        header: ObjectHeader::new(),
        values: IntSet::empty(),
    })
}

#[no_mangle]
pub extern "C" fn hr_set_get_empty() -> *mut hr_set_t {
    hr_set_t::empty()
}

/// # Safety
/// `set` must be `NULL` or live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_reference(set: *mut hr_set_t) -> *mut hr_set_t {
    // SAFETY: `reference` needs `set` to be `NULL` or live, which this
    // function requires.
    unsafe { object::reference(set) }
}

/// # Safety
/// `set` must be `NULL` or live, and the caller must own its reference.
#[no_mangle]
pub unsafe extern "C" fn hr_set_destroy(set: *mut hr_set_t) {
    // SAFETY: `destroy` needs `set` to be `NULL` or live, and the reference
    // it gives up to be its caller's own. This function requires both.
    unsafe { object::destroy(set) };
}

/// # Safety
/// `set` must be `NULL` or live, and `key` must outlive it.
#[no_mangle]
pub unsafe extern "C" fn hr_set_set_user_data(
    set: *mut hr_set_t,
    key: *const hr_user_data_key_t,
    data: *mut c_void,
    destroy: hr_destroy_func_t,
    replace: hr_bool_t,
) -> hr_bool_t {
    // SAFETY: `set_user_data` needs `set` to be `NULL` or live, and `key` to
    // outlive it. This function requires both.
    unsafe { object::set_user_data(set, key, data, destroy, replace != 0) }.into()
}

/// # Safety
/// `set` must be `NULL` or live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_get_user_data(
    set: *const hr_set_t,
    key: *const hr_user_data_key_t,
) -> *mut c_void {
    // SAFETY: `get_user_data` needs `set` to be `NULL` or live, which this
    // function requires.
    unsafe { object::get_user_data(set.cast_mut(), key) }
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_clear(set: *mut hr_set_t) {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    // `as_mutable` returns a reference only for a set that takes changes,
    // and modifying one takes exclusive access to it (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        set.values.clear();
    }
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_add(set: *mut hr_set_t, value: hr_codepoint_t) {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    // `as_mutable` returns a reference only for a set that takes changes,
    // and modifying one takes exclusive access to it (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        set.add(value);
    }
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_has(set: *const hr_set_t, value: hr_codepoint_t) -> hr_bool_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    if value == HR_SET_VALUE_INVALID {
        return set.values.is_inverted().into();
    }
    set.values.contains(value).into()
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_is_empty(set: *const hr_set_t) -> hr_bool_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    set.values.is_empty().into()
}

/// Returns false for the inert empty singleton. Rust allocation failures abort.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_allocation_successful(set: *const hr_set_t) -> hr_bool_t {
    // SAFETY: `or_empty` needs `set` to be `NULL` or live. It is `NULL`, or
    // live by this function's contract. `is_immutable` needs the same of
    // what it is given, which is the reference `or_empty` returns: to that
    // set, or to the empty one.
    (!unsafe { object::is_immutable(object::or_empty(set)) }).into()
}

/// Copies the contents, without copying user data.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_copy(set: *const hr_set_t) -> *mut hr_set_t {
    object::create(hr_set_t {
        header: ObjectHeader::new(),
        // SAFETY: `set` is `NULL`, or live by this function's contract.
        values: unsafe { object::or_empty(set) }.values.clone(),
    })
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_invert(set: *mut hr_set_t) {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    // `as_mutable` returns a reference only for a set that takes changes,
    // and modifying one takes exclusive access to it (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        set.invert();
    }
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_is_inverted(set: *const hr_set_t) -> hr_bool_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    unsafe { object::or_empty(set) }.values.is_inverted().into()
}

/// Adds the inclusive range. Reversed ranges are ignored. An invalid `last`
/// is ignored for ordinary sets and extends to the end for inverted sets.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_add_range(
    set: *mut hr_set_t,
    first: hr_codepoint_t,
    last: hr_codepoint_t,
) {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    // `as_mutable` returns a reference only for a set that takes changes,
    // and modifying one takes exclusive access to it (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        if first <= last
            && first != HR_SET_VALUE_INVALID
            && (last != HR_SET_VALUE_INVALID || set.values.is_inverted())
        {
            set.values
                .insert_range(first..=last.min(HR_SET_VALUE_INVALID - 1));
        }
    }
}

/// Adds codepoints supplied in increasing order.
///
/// # Safety
/// `set` must be live. `sorted_codepoints` must point to
/// `num_codepoints` readable elements, or be `NULL` when the count is zero.
#[no_mangle]
pub unsafe extern "C" fn hr_set_add_sorted_array(
    set: *mut hr_set_t,
    sorted_codepoints: *const hr_codepoint_t,
    num_codepoints: core::ffi::c_uint,
) {
    if num_codepoints == 0 || sorted_codepoints.is_null() {
        return;
    }
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    // `as_mutable` returns a reference only for a set that takes changes,
    // and modifying one takes exclusive access to it (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        // SAFETY: `sorted_codepoints` was checked above not to be `NULL`, and
        // points to `num_codepoints` readable elements by this function's
        // contract. The slice is read here and not kept.
        let values =
            unsafe { core::slice::from_raw_parts(sorted_codepoints, num_codepoints as usize) };
        set.values.extend(
            values
                .iter()
                .copied()
                .filter(|&v| v != HR_SET_VALUE_INVALID),
        );
    }
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_del(set: *mut hr_set_t, value: hr_codepoint_t) {
    if value != HR_SET_VALUE_INVALID {
        // SAFETY: `set` is `NULL`, or live by this function's contract.
        // `as_mutable` returns a reference only for a set that takes
        // changes, and modifying one takes exclusive access to it (README,
        // "Threading").
        if let Some(set) = unsafe { object::as_mutable(set) } {
            set.values.remove(value);
        }
    }
}

/// Deletes the inclusive range. An invalid `last` extends to the end for
/// ordinary sets and is ignored for inverted sets.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_del_range(
    set: *mut hr_set_t,
    first: hr_codepoint_t,
    last: hr_codepoint_t,
) {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    // `as_mutable` returns a reference only for a set that takes changes,
    // and modifying one takes exclusive access to it (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        if first <= last
            && first != HR_SET_VALUE_INVALID
            && (last != HR_SET_VALUE_INVALID || !set.values.is_inverted())
        {
            set.values
                .remove_range(first..=last.min(HR_SET_VALUE_INVALID - 1));
        }
    }
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_is_equal(
    set: *const hr_set_t,
    other: *const hr_set_t,
) -> hr_bool_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    // SAFETY: `other` is `NULL`, or live by this function's contract.
    let other = unsafe { object::or_empty(other) };
    (set.values == other.values).into()
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_intersects(
    set: *const hr_set_t,
    other: *const hr_set_t,
) -> hr_bool_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    // SAFETY: `other` is `NULL`, or live by this function's contract.
    let other = unsafe { object::or_empty(other) };
    set.values.intersects_set(&other.values).into()
}

/// Equal sets have equal hashes. The hash value is implementation dependent.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_hash(set: *const hr_set_t) -> core::ffi::c_uint {
    let mut hash = DefaultHasher::new();
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    unsafe { object::or_empty(set) }.values.hash(&mut hash);
    hash.finish() as core::ffi::c_uint
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_is_subset(
    set: *const hr_set_t,
    larger_set: *const hr_set_t,
) -> hr_bool_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    // SAFETY: `larger_set` is `NULL`, or live by this function's contract.
    let larger = unsafe { object::or_empty(larger_set) };
    set.values.is_subset(&larger.values).into()
}

// Check pointer identity before making references: the C API permits self
// assignment and self operations, but Rust cannot alias &mut and &.
//
/// # Safety
/// Both sets must be `NULL` or live.
unsafe fn combine(
    set: *mut hr_set_t,
    other: *const hr_set_t,
    op: fn(&mut IntSet<u32>, &IntSet<u32>),
    subtract_self: bool,
) {
    let other = if other.is_null() {
        hr_set_t::empty().cast_const()
    } else {
        other
    };
    if core::ptr::eq(set, other) {
        if subtract_self {
            // SAFETY: `hr_set_clear` takes `NULL` or a live set, which this
            // function requires `set` to be.
            unsafe { hr_set_clear(set) };
        }
        return;
    }
    // SAFETY: `other` is not `NULL` here. It is the empty set, or the
    // caller's own pointer, which this function requires to be live.
    let other = unsafe { object::or_empty(other) };
    // SAFETY: `set` is `NULL` or live by this function's contract, and the
    // reference `as_mutable` may return is not aliased. `other` is a
    // different set, its pointer having compared unequal above, and
    // modifying a set that takes changes takes exclusive access to it
    // (README, "Threading").
    if let Some(set) = unsafe { object::as_mutable(set) } {
        op(&mut set.values, &other.values);
    }
}

/// Replaces the contents, retaining the destination's user data.
///
/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_set(set: *mut hr_set_t, other: *const hr_set_t) {
    // SAFETY: `combine` needs `set` and `other` to be `NULL` or live. Each
    // is `NULL`, or live by this function's contract.
    unsafe { combine(set, other, IntSet::clone_from, false) };
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_union(set: *mut hr_set_t, other: *const hr_set_t) {
    // SAFETY: `combine` needs `set` and `other` to be `NULL` or live. Each
    // is `NULL`, or live by this function's contract.
    unsafe { combine(set, other, IntSet::union, false) };
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_intersect(set: *mut hr_set_t, other: *const hr_set_t) {
    // SAFETY: `combine` needs `set` and `other` to be `NULL` or live. Each
    // is `NULL`, or live by this function's contract.
    unsafe { combine(set, other, IntSet::intersect, false) };
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_subtract(set: *mut hr_set_t, other: *const hr_set_t) {
    // SAFETY: `combine` needs `set` and `other` to be `NULL` or live. Each
    // is `NULL`, or live by this function's contract.
    unsafe { combine(set, other, IntSet::subtract, true) };
}

/// # Safety
/// Both sets must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_symmetric_difference(set: *mut hr_set_t, other: *const hr_set_t) {
    // SAFETY: `combine` needs `set` and `other` to be `NULL` or live. Each
    // is `NULL`, or live by this function's contract.
    unsafe { combine(set, other, IntSet::symmetric_difference, true) };
}

/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_get_population(set: *const hr_set_t) -> core::ffi::c_uint {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let values = &unsafe { object::or_empty(set) }.values;
    values.len() as core::ffi::c_uint
}

/// Returns the smallest value, or `HR_SET_VALUE_INVALID` if empty.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_get_min(set: *const hr_set_t) -> hr_codepoint_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    unsafe { object::or_empty(set) }
        .values
        .first()
        .unwrap_or(HR_SET_VALUE_INVALID)
}

/// Returns the largest value, or `HR_SET_VALUE_INVALID` if empty.
///
/// # Safety
/// `set` must be live.
#[no_mangle]
pub unsafe extern "C" fn hr_set_get_max(set: *const hr_set_t) -> hr_codepoint_t {
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    unsafe { object::or_empty(set) }
        .values
        .last()
        .unwrap_or(HR_SET_VALUE_INVALID)
}

/// Finds the next value. Start with `HR_SET_VALUE_INVALID`; exhaustion writes
/// that value again.
///
/// # Safety
/// `set` must be live. `codepoint` must be writable.
#[no_mangle]
pub unsafe extern "C" fn hr_set_next(
    set: *const hr_set_t,
    codepoint: *mut hr_codepoint_t,
) -> hr_bool_t {
    // SAFETY: `as_mut` needs `codepoint` to be `NULL`, or aligned, set, and
    // this call's to read and write while the reference is used. This
    // function's contract has it writable, and the README ("Object
    // lifetime") has an iteration cursor set before the call.
    let Some(codepoint) = (unsafe { codepoint.as_mut() }) else {
        return 0;
    };
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    *codepoint = unsafe { object::or_empty(set) }.next(*codepoint);
    (*codepoint != HR_SET_VALUE_INVALID).into()
}

/// Finds the preceding value. Start with `HR_SET_VALUE_INVALID`; exhaustion
/// writes that value again.
///
/// # Safety
/// `set` must be live. `codepoint` must be writable.
#[no_mangle]
pub unsafe extern "C" fn hr_set_previous(
    set: *const hr_set_t,
    codepoint: *mut hr_codepoint_t,
) -> hr_bool_t {
    // SAFETY: `as_mut` needs `codepoint` to be `NULL`, or aligned, set, and
    // this call's to read and write while the reference is used. This
    // function's contract has it writable, and the README ("Object
    // lifetime") has an iteration cursor set before the call.
    let Some(codepoint) = (unsafe { codepoint.as_mut() }) else {
        return 0;
    };
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    *codepoint = unsafe { object::or_empty(set) }
        .values
        .previous_before(*codepoint)
        .unwrap_or(HR_SET_VALUE_INVALID);
    (*codepoint != HR_SET_VALUE_INVALID).into()
}

/// Finds the next contiguous range after `*last`. Start with
/// `HR_SET_VALUE_INVALID`; exhaustion writes it to both outputs.
///
/// # Safety
/// `set` must be live. `first` and `last` must be writable.
#[no_mangle]
pub unsafe extern "C" fn hr_set_next_range(
    set: *const hr_set_t,
    first: *mut hr_codepoint_t,
    last: *mut hr_codepoint_t,
) -> hr_bool_t {
    if first.is_null() || last.is_null() {
        return 0;
    }
    // SAFETY: `last` was checked above not to be `NULL`, and is writable by
    // this function's contract. It is the iteration cursor, which the
    // README ("Object lifetime") has set before the call, so it holds a
    // value to read.
    let start = unsafe { *last }.wrapping_add(1);
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let range = unsafe { object::or_empty(set) }
        .values
        .next_range_from(start);
    let (a, b) = range.map_or((HR_SET_VALUE_INVALID, HR_SET_VALUE_INVALID), |r| {
        (*r.start(), *r.end())
    });
    // SAFETY: `first` and `last` were checked above not to be `NULL`, and
    // are writable by this function's contract. Neither write reads what
    // was there, so `first` need not have been set.
    unsafe {
        *first = a;
        *last = b;
    }
    (a != HR_SET_VALUE_INVALID).into()
}

/// Finds the preceding contiguous range before `*first`. Start with
/// `HR_SET_VALUE_INVALID`; exhaustion writes it to both outputs.
///
/// # Safety
/// `set` must be live. `first` and `last` must be writable.
#[no_mangle]
pub unsafe extern "C" fn hr_set_previous_range(
    set: *const hr_set_t,
    first: *mut hr_codepoint_t,
    last: *mut hr_codepoint_t,
) -> hr_bool_t {
    if first.is_null() || last.is_null() {
        return 0;
    }
    // SAFETY: `first` was checked above not to be `NULL`, and is writable by
    // this function's contract. It is the iteration cursor, which the
    // README ("Object lifetime") has set before the call, so it holds a
    // value to read.
    let end = unsafe { *first };
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    let range = end
        .checked_sub(1)
        .and_then(|last| set.values.previous_range_from(last));
    let (a, b) = range.map_or((HR_SET_VALUE_INVALID, HR_SET_VALUE_INVALID), |r| {
        (*r.start(), *r.end())
    });
    // SAFETY: `first` and `last` were checked above not to be `NULL`, and
    // are writable by this function's contract. Neither write reads what
    // was there, so `last` need not have been set.
    unsafe {
        *first = a;
        *last = b;
    }
    (a != HR_SET_VALUE_INVALID).into()
}

/// Writes at most `size` values after `codepoint`. Start with
/// `HR_SET_VALUE_INVALID`. Returns the number written.
///
/// # Safety
/// `set` must be live. `out` must point to `size` writable elements,
/// or be `NULL` when `size` is zero.
#[no_mangle]
pub unsafe extern "C" fn hr_set_next_many(
    set: *const hr_set_t,
    codepoint: hr_codepoint_t,
    out: *mut hr_codepoint_t,
    size: core::ffi::c_uint,
) -> core::ffi::c_uint {
    if size == 0 || out.is_null() {
        return 0;
    }
    // SAFETY: `set` is `NULL`, or live by this function's contract.
    let set = unsafe { object::or_empty(set) };
    let mut count = 0;
    let mut value = codepoint;
    while count < size {
        value = set.next(value);
        if value == HR_SET_VALUE_INVALID {
            break;
        }
        // SAFETY: `out` points to `size` writable elements by this function's
        // contract, and `count` is short of `size`.
        unsafe { out.add(count as usize).write(value) };
        count += 1;
    }
    count
}

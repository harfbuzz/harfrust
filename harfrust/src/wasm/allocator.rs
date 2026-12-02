use wasmi::{Caller, Memory, Store};

use super::{ptr_add, read_u32};
use crate::wasm::Host;
use alloc::collections::{BTreeMap, BTreeSet};
use core::num::NonZeroU32;

/// Pages the host takes at a time when it needs room for the module. A block
/// larger than this gets the pages it needs.
const ALLOC_PAGES_MIN: u32 = 4;

/// A block of the guest's memory that the host handed out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Block {
    len: u32,
    free: bool,
}

/// The host's allocator for the pages it takes in the guest's memory.
///
/// The blocks are recorded here, in offsets: the memory can move when it
/// grows, and an offset survives that where a pointer would not. The memory
/// cannot shrink, so what matters is the room the host has live rather than
/// what it has ever asked for.
///
/// The module decides how many blocks there are, so nothing here looks
/// through them all: a block is found by its offset, and a free one by its
/// length.
#[derive(Default)]
pub(crate) struct Heap {
    /// The blocks handed out or freed, by offset.
    blocks: BTreeMap<u32, Block>,
    /// The length and offset of each free block, so that the smallest one a
    /// request fits in is the first found.
    free: BTreeSet<(u32, u32)>,
    /// The next address to hand out, and the end of the pages taken.
    next: u32,
    end: u32,
}

impl Heap {
    /// Takes a block of `size` bytes within the pages taken so far.
    fn alloc_within(&mut self, size: NonZeroU32) -> Option<u32> {
        if let Some(&(len, offset)) = self.free.range((size.get(), 0)..).next() {
            return Some(self.take_free(offset, len, size));
        }
        let stop = self.next.checked_add(size.get())?;
        if stop > self.end {
            return None;
        }
        let offset = self.next;
        self.next = stop;
        self.place(offset, size.get());
        Some(offset)
    }

    /// Takes `pages` pages from `start`, placing a block of `size` bytes at
    /// the beginning and leaving the rest for later requests.
    fn grow(&mut self, start: u32, pages: u32, size: NonZeroU32) -> Option<u32> {
        let end = start.checked_add(pages.checked_mul(65536)?)?;
        let stop = start.checked_add(size.get())?;
        if stop > end {
            return None;
        }
        self.next = stop;
        self.end = end;
        self.place(start, size.get());
        Some(start)
    }

    /// Returns the block at `offset` to the heap.
    ///
    /// An offset the host never handed out is ignored, as is one that is
    /// already free: a guest may put its own pointer in one of these
    /// structures, or return the same block twice.
    pub fn free(&mut self, offset: u32) {
        let Some(block) = self.blocks.get(&offset).copied() else {
            return;
        };
        if block.free {
            return;
        }
        let mut start = offset;
        let mut len = block.len;
        // Join the block with its neighbours when they are free and touch.
        let after = offset.saturating_add(len);
        if let Some(next) = self.blocks.get(&after).copied().filter(|next| next.free) {
            self.blocks.remove(&after);
            self.free.remove(&(next.len, after));
            len = len.saturating_add(next.len);
        }
        if let Some((&before, &previous)) = self.blocks.range(..offset).next_back() {
            if previous.free && before.saturating_add(previous.len) == offset {
                self.blocks.remove(&offset);
                self.free.remove(&(previous.len, before));
                start = before;
                len = len.saturating_add(previous.len);
            }
        }
        self.blocks.insert(start, Block { len, free: true });
        self.free.insert((len, start));
    }

    /// Takes the start of the free block of `len` bytes at `offset`, leaving
    /// whatever is left of it free.
    ///
    /// The size is not zero, so the rest of the block, if any, starts after
    /// the block taken: a block of no bytes would leave it at the same offset,
    /// where it would overwrite the record of the block just placed.
    fn take_free(&mut self, offset: u32, len: u32, size: NonZeroU32) -> u32 {
        let size = size.get();
        self.free.remove(&(len, offset));
        self.place(offset, size);
        if let Some(rest) = len.checked_sub(size).filter(|rest| *rest > 0) {
            self.blocks.insert(
                offset + size,
                Block {
                    len: rest,
                    free: true,
                },
            );
            self.free.insert((rest, offset + size));
        }
        offset
    }

    /// Records a block of `len` bytes at `offset`.
    fn place(&mut self, offset: u32, len: u32) {
        self.blocks.insert(offset, Block { len, free: false });
    }
}

/// Allocates from the guest memory for the host.
///
/// The host takes pages at the end of the memory for its own use, so what it
/// hands out cannot collide with the guest's own heap. A block the guest has
/// returned is handed out again before any more pages are taken.
fn alloc_in<'a, 'b: 'a, 'c: 'a>(
    mut ctx: impl wasmi::AsContextMut<Data = Host<'a, 'b, 'c>>,
    memory: Memory,
    size: u32,
    align: u32,
) -> Option<u32> {
    // A block is at least one byte, since `align_up` rounds up to an
    // alignment of at least 8.
    let size = NonZeroU32::new(align_up(size.max(1), align)?)?;
    if let Some(offset) = ctx.as_context_mut().data_mut().heap.alloc_within(size) {
        return Some(offset);
    }

    // The memory's size is a whole number of pages, which is aligned enough
    // for any block.
    let start = u32::try_from(memory.data_size(&ctx)).ok()?;
    let needed = size.get().div_ceil(65536);
    let wanted = needed.max(ALLOC_PAGES_MIN);
    // A module with little room left may only grow by what the block needs.
    let pages = match memory.grow(&mut ctx, u64::from(wanted)) {
        Ok(_) => wanted,
        Err(_) if wanted > needed => {
            memory.grow(&mut ctx, u64::from(needed)).ok()?;
            needed
        }
        Err(_) => return None,
    };
    ctx.as_context_mut()
        .data_mut()
        .heap
        .grow(start, pages, size)
}

/// Returns to the heap the block a guest structure's pointer field names.
///
/// Only a pointer the host handed out is in the heap; one the guest put there
/// itself is left alone.
pub(super) fn free_field(
    caller: &mut Caller<'_, Host<'_, '_, '_>>,
    memory: Memory,
    base: u32,
    offset: u32,
) {
    let Some(addr) = ptr_add(base, offset) else {
        return;
    };
    let Some(ptr) = read_u32(&*caller, memory, addr) else {
        return;
    };
    caller.data_mut().heap.free(ptr);
}

/// Allocates from the guest memory used by a host function.
pub(super) fn host_alloc(
    caller: &mut Caller<'_, Host<'_, '_, '_>>,
    size: u32,
    align: u32,
) -> Option<u32> {
    let memory = caller.data().memory?;
    alloc_in(caller, memory, size, align)
}

/// Allocates from the guest memory outside a host function.
pub(super) fn store_alloc(
    store: &mut Store<Host<'_, '_, '_>>,
    memory: Memory,
    size: u32,
    align: u32,
) -> Option<u32> {
    alloc_in(store, memory, size, align)
}

fn align_up(value: u32, align: u32) -> Option<u32> {
    let align = align.max(8);
    value
        .checked_add(align - 1)
        .map(|value| value & !(align - 1))
}

#[cfg(test)]
mod tests {
    use super::{Block, Heap, ALLOC_PAGES_MIN};
    use alloc::vec::Vec;
    use core::num::NonZeroU32;

    /// The size of a block, which the heap never takes as zero.
    fn size(len: u32) -> NonZeroU32 {
        NonZeroU32::new(len).unwrap()
    }

    /// A heap with four pages taken, as the first allocation leaves it.
    fn heap() -> Heap {
        let mut heap = Heap::default();
        assert_eq!(heap.grow(65536, ALLOC_PAGES_MIN, size(32)), Some(65536));
        heap
    }

    #[test]
    fn blocks_are_taken_from_the_pages_grown() {
        let mut heap = heap();
        assert_eq!(heap.alloc_within(size(64)), Some(65568));
        assert_eq!(heap.alloc_within(size(64)), Some(65632));
        // Four pages, less the 32 bytes the growth placed first.
        assert_eq!(heap.alloc_within(size(4 * 65536)), None);
        assert_eq!(heap.alloc_within(size(4 * 65536 - 32 - 128)), Some(65696));
    }

    #[test]
    fn a_freed_block_is_used_again() {
        let mut heap = heap();
        let first = heap.alloc_within(size(64)).unwrap();
        let second = heap.alloc_within(size(64)).unwrap();
        heap.free(second);
        // Freeing the same block twice is ignored, as are offsets the host
        // never handed out.
        heap.free(second);
        heap.free(0);
        heap.free(first - 8);
        assert_eq!(heap.alloc_within(size(64)), Some(second));
        // The block is in use again, so the next request goes after it.
        assert_eq!(heap.alloc_within(size(64)), Some(second + 64));
    }

    #[test]
    fn neighbours_join_when_freed() {
        let mut heap = heap();
        let first = heap.alloc_within(size(64)).unwrap();
        let second = heap.alloc_within(size(64)).unwrap();
        let third = heap.alloc_within(size(64)).unwrap();
        heap.free(second);
        heap.free(first);
        heap.free(third);
        // One block of 192 bytes now, which no single block held before.
        assert_eq!(heap.alloc_within(size(192)), Some(first));
        assert_eq!(
            heap.blocks[&first],
            Block {
                len: 192,
                free: false,
            }
        );
    }

    #[test]
    fn neighbours_across_a_gap_are_not_joined() {
        let mut heap = heap();
        let before_gap = heap.alloc_within(size(64)).unwrap();
        // A page the guest took for itself lies between the two regions the
        // host took, so the blocks either side of it do not touch.
        let after_gap = heap
            .grow(65536 + 4 * 65536 + 65536, ALLOC_PAGES_MIN, size(64))
            .unwrap();
        // The free block before the gap is not the neighbour of the one after
        // it, and there is no block after that one to join with either.
        heap.free(before_gap);
        assert_eq!(heap.free.len(), 1);
        heap.free(after_gap);
        // Two free blocks rather than one of 128 bytes.
        assert_eq!(heap.free.len(), 2);
        assert_eq!(
            heap.blocks[&before_gap],
            Block {
                len: 64,
                free: true,
            }
        );
        assert_eq!(
            heap.blocks[&after_gap],
            Block {
                len: 64,
                free: true,
            }
        );
        // Neither free block holds 128 bytes, so the room after them is used.
        assert_eq!(heap.alloc_within(size(128)), Some(after_gap + 64));
        assert_eq!(heap.free.len(), 2);
    }

    #[test]
    fn a_free_block_is_split_and_the_rest_kept() {
        let mut heap = heap();
        let first = heap.alloc_within(size(128)).unwrap();
        heap.free(first);
        assert_eq!(heap.alloc_within(size(64)), Some(first));
        assert_eq!(heap.alloc_within(size(64)), Some(first + 64));
        assert_eq!(
            heap.blocks[&first],
            Block {
                len: 64,
                free: false,
            }
        );
    }

    #[test]
    fn a_block_is_not_taken_from_the_middle_of_another() {
        let mut heap = heap();
        let first = heap.alloc_within(size(64)).unwrap();
        let second = heap.alloc_within(size(64)).unwrap();
        // The second block is not free, so a request larger than the first
        // block's remains goes after both rather than into either.
        heap.free(first);
        assert_eq!(heap.alloc_within(size(128)), Some(second + 64));
    }

    #[test]
    fn the_smallest_free_block_that_fits_is_taken() {
        let mut heap = heap();
        let large = heap.alloc_within(size(128)).unwrap();
        // A block in use after each, so that they do not join the room left.
        assert_eq!(heap.alloc_within(size(64)), Some(large + 128));
        let small = heap.alloc_within(size(64)).unwrap();
        assert_eq!(heap.alloc_within(size(64)), Some(small + 64));
        heap.free(large);
        heap.free(small);
        // The larger block comes first in the memory and is left whole.
        assert_eq!(heap.alloc_within(size(64)), Some(small));
        assert_eq!(heap.alloc_within(size(128)), Some(large));
        assert!(heap.free.is_empty());
    }

    #[test]
    fn free_blocks_are_found_among_many_kept() {
        let mut heap = heap();
        let blocks: Vec<u32> = (0..1024)
            .map(|_| heap.alloc_within(size(64)).unwrap())
            .collect();
        // Every other block is freed, so none of them touch.
        for block in blocks.iter().step_by(2) {
            heap.free(*block);
        }
        assert_eq!(heap.free.len(), 512);
        // Nothing free holds 128 bytes, and every free block holds 64.
        let after = heap.alloc_within(size(128)).unwrap();
        assert!(after > blocks[1023]);
        for block in blocks.iter().step_by(2) {
            assert_eq!(heap.alloc_within(size(64)), Some(*block));
        }
        assert!(heap.free.is_empty());
        // With all of them freed, one block is left.
        heap.free(after);
        for block in &blocks {
            heap.free(*block);
        }
        assert_eq!(heap.free.len(), 1);
        assert_eq!(heap.alloc_within(size(1024 * 64 + 128)), Some(blocks[0]));
    }
}

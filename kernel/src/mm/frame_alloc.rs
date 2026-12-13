//! Architecture-neutral Limine page-frame allocator.
//!
//! Physical page numbers form the bitmap index space.  All bitmap bits start
//! reserved; only pages in Limine `MEMMAP_USABLE` entries are released.  This
//! deliberately supports sparse physical maps rather than treating the highest
//! usable address as a contiguous RAM range.

use crate::mm::bitmap::PageMan;
use limine::memmap;
use limine::request::{HhdmRequest, MemmapRequest};
use spin::{Lazy, Mutex};

pub const PAGE_SIZE: usize = 4096;

#[used]
#[unsafe(link_section = ".requests")]
static HHDM_REQUEST: HhdmRequest = HhdmRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static MEMMAP_REQUEST: MemmapRequest = MemmapRequest::new();

pub static ALLOCATOR_STATE: Lazy<Mutex<Option<PageMan>>> = Lazy::new(|| Mutex::new(None));

/// Initialise the bitmap in a Limine-usable HHDM page and return the HHDM
/// offset together with the exclusive upper bound of the physical map. This
/// must run exactly once before allocations are attempted.
pub fn init() -> (u64, u64) {
    let hhdm = HHDM_REQUEST
        .response()
        .expect("mm: Limine did not provide an HHDM response");
    let memmap = MEMMAP_REQUEST
        .response()
        .expect("mm: Limine did not provide a memory-map response");

    let max_address = memmap
        .entries()
        .iter()
        .filter(|entry| entry.type_ == memmap::MEMMAP_USABLE)
        .map(|entry| entry.base.saturating_add(entry.length))
        .max()
        .expect("mm: Limine did not provide usable memory");
    let total_pages = max_address.div_ceil(PAGE_SIZE as u64);
    let bitmap_size = PageMan::calc_size(total_pages);

    let bitmap_address = memmap
        .entries()
        .iter()
        .filter(|entry| entry.type_ == memmap::MEMMAP_USABLE)
        .find_map(|entry| {
            let start = align_up(entry.base, PAGE_SIZE as u64);
            let end = align_down(entry.base.saturating_add(entry.length), PAGE_SIZE as u64);
            (end.saturating_sub(start) >= bitmap_size.2).then_some(start)
        })
        .expect("mm: no usable range large enough for frame allocator metadata");

    let bitmap_words = unsafe {
        core::slice::from_raw_parts_mut(
            (hhdm.offset + bitmap_address) as *mut usize,
            bitmap_size.0 as usize,
        )
    };
    let references = unsafe {
        core::slice::from_raw_parts_mut(
            (hhdm.offset + bitmap_address + bitmap_size.0 * core::mem::size_of::<usize>() as u64)
                as *mut u8,
            bitmap_size.1 as usize,
        )
    };
    let mut pages = PageMan::new(bitmap_words, references);

    for entry in memmap
        .entries()
        .iter()
        .filter(|entry| entry.type_ == memmap::MEMMAP_USABLE)
    {
        let start = align_up(entry.base, PAGE_SIZE as u64) / PAGE_SIZE as u64;
        let end = align_down(entry.base.saturating_add(entry.length), PAGE_SIZE as u64)
            / PAGE_SIZE as u64;
        pages.set_range(start as usize, end as usize, true);
    }

    let metadata_start = bitmap_address / PAGE_SIZE as u64;
    let metadata_end = (bitmap_address + bitmap_size.2).div_ceil(PAGE_SIZE as u64);
    pages.set_range(metadata_start as usize, metadata_end as usize, false);
    *ALLOCATOR_STATE.lock() = Some(pages);

    // Allocator diagnostics intentionally stay disabled here: x86_64 creates
    // the framebuffer console after `mm::init()`.
    // crate::println!(
    //     "[DEBUG] mm: managing {total_pages} page indices; bitmap at 0x{bitmap_address:x}, {} KiB",
    //     bitmap_size.2.div_ceil(1024)
    // );
    (hhdm.offset, max_address)
}

pub fn alloc_physical_page() -> Option<u64> {
    let mut state = ALLOCATOR_STATE.lock();
    let pages = state.as_mut()?;
    for index in 0..pages.len() {
        if pages.get(index) {
            pages.set(index, false);
            let address = (index * PAGE_SIZE) as u64;
            // crate::println!("[DEBUG] page_alloc: allocated frame 0x{address:x}");
            return Some(address);
        }
    }
    None
}

pub fn dealloc_physical_page(address: u64) {
    if !address.is_multiple_of(PAGE_SIZE as u64) {
        // crate::println!("[WARN] mm: refusing unaligned frame free 0x{address:x}");
        return;
    }
    let index = (address / PAGE_SIZE as u64) as usize;
    let mut state = ALLOCATOR_STATE.lock();
    let Some(pages) = state.as_mut() else {
        // crate::println!("[WARN] mm: frame allocator not initialized");
        return;
    };
    if index >= pages.len() || pages.get(index) {
        // crate::println!("[WARN] mm: detected invalid or double free on page 0x{address:x}");
        return;
    }
    pages.set(index, true);
    // crate::println!("[DEBUG] page_alloc: freed frame 0x{address:x}");
}

pub fn find_continuous_mem(count: usize) -> Option<u64> {
    find_aligned_continuous_mem(count, PAGE_SIZE)
}

pub fn dealloc_continuous_mem(address: u64, count: usize) {
    for page in 0..count {
        dealloc_physical_page(address + (page * PAGE_SIZE) as u64);
    }
}

pub fn find_aligned_continuous_mem(count: usize, alignment: usize) -> Option<u64> {
    if count == 0
        || !alignment.is_power_of_two()
        || alignment < PAGE_SIZE
        || !alignment.is_multiple_of(PAGE_SIZE)
    {
        return None;
    }

    let alignment_pages = alignment / PAGE_SIZE;
    let mut run = 0;
    let mut state = ALLOCATOR_STATE.lock();
    let pages = state.as_mut()?;
    for index in 0..pages.len() {
        run = if pages.get(index) { run + 1 } else { 0 };
        if run == count {
            let first = index + 1 - count;
            if first.is_multiple_of(alignment_pages) {
                pages.set_range(first, index + 1, false);
                let address = (first * PAGE_SIZE) as u64;
                // crate::println!("[DEBUG] page_alloc: reserved {count} frames at 0x{address:x}");
                return Some(address);
            }
            run -= 1;
        }
    }
    None
}

pub fn page_incref(address: u64) {
    let mut state = ALLOCATOR_STATE.lock();
    state
        .as_mut()
        .expect("mm: frame allocator not initialized")
        .incref((address / PAGE_SIZE as u64) as usize);
}

pub fn page_decref(address: u64) {
    let mut state = ALLOCATOR_STATE.lock();
    state
        .as_mut()
        .expect("mm: frame allocator not initialized")
        .decref((address / PAGE_SIZE as u64) as usize);
}

pub fn page_getref(address: u64) -> u8 {
    ALLOCATOR_STATE
        .lock()
        .as_ref()
        .expect("mm: frame allocator not initialized")
        .getref((address / PAGE_SIZE as u64) as usize)
}

pub fn test() {
    let first = alloc_physical_page().expect("mm: frame allocation test failed");
    let second = alloc_physical_page().expect("mm: frame allocation test failed");
    crate::println!("[DEBUG] page_alloc: allocation test frames 0x{first:x}, 0x{second:x}");
    dealloc_physical_page(second);
    dealloc_physical_page(first);
}

const fn align_up(value: u64, alignment: u64) -> u64 {
    (value + alignment - 1) & !(alignment - 1)
}

const fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

pub mod bitmap;
pub mod frame_alloc;

#[cfg(target_arch = "x86_64")]
pub mod dma;
#[cfg(target_arch = "x86_64")]
pub mod page_alloc;
#[cfg(target_arch = "x86_64")]
pub mod paging;

use core::sync::atomic::{AtomicU64, Ordering};

use good_memory_allocator::SpinLockedAllocator;

#[global_allocator]
static ALLOCATOR: SpinLockedAllocator = SpinLockedAllocator::empty();

static OFFSET: AtomicU64 = AtomicU64::new(0);
const INITIAL_HEAP_PAGES: usize = 2048;

/// Initialise common Limine physical-frame and heap allocation state.
pub fn init() {
    let offset = frame_alloc::init();
    OFFSET.store(offset, Ordering::Release);

    let heap_physical = frame_alloc::find_continuous_mem(INITIAL_HEAP_PAGES)
        .expect("mm: unable to reserve initial kernel heap");
    let heap_size = INITIAL_HEAP_PAGES * frame_alloc::PAGE_SIZE;

    unsafe {
        ALLOCATOR.init(phys_to_virt(heap_physical) as usize, heap_size);
    }

    #[cfg(target_arch = "riscv64")]
    {
        crate::println!(
            "[DEBUG] mm: initialized {} MiB heap at physical 0x{heap_physical:x}",
            heap_size / (1024 * 1024)
        );
        frame_alloc::test();
    }
}

pub fn phys_to_virt(address: u64) -> u64 {
    address
        .checked_add(OFFSET.load(Ordering::Acquire))
        .expect("mm: physical-to-virtual address overflow")
}

pub fn convert_unit(size: u64) -> (f32, &'static str) {
    let mut tf = size as f32;
    let mut level = 0;
    while tf > 1024.0 {
        tf /= 1024.0;
        level += 1;
    }
    (tf, ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"][level])
}

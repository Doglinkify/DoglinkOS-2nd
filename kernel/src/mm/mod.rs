pub mod bitmap;
pub mod frame_alloc;

#[cfg(target_arch = "x86_64")]
pub mod dma;

use core::sync::atomic::{AtomicU64, Ordering};

use good_memory_allocator::SpinLockedAllocator;

#[global_allocator]
static ALLOCATOR: SpinLockedAllocator = SpinLockedAllocator::empty();

static OFFSET: AtomicU64 = AtomicU64::new(0);
static HHDM_PHYSICAL_LIMIT: AtomicU64 = AtomicU64::new(0);
const INITIAL_HEAP_PAGES: usize = 2048;

/// Initialise common Limine physical-frame and heap allocation state.
pub fn init() {
    let (offset, physical_limit) = frame_alloc::init();
    OFFSET.store(offset, Ordering::Release);
    HHDM_PHYSICAL_LIMIT.store(physical_limit, Ordering::Release);
    assert_eq!(
        virt_to_phys(phys_to_virt(0)),
        Some(0),
        "mm: HHDM virtual-to-physical translation failed"
    );

    let heap_physical = frame_alloc::find_continuous_mem(INITIAL_HEAP_PAGES)
        .expect("mm: unable to reserve initial kernel heap");
    let heap_size = INITIAL_HEAP_PAGES * frame_alloc::PAGE_SIZE;

    unsafe {
        ALLOCATOR.init(phys_to_virt(heap_physical) as usize, heap_size);
    }

    crate::println!(
        "[DEBUG] mm: initialized {} MiB heap at physical 0x{heap_physical:x}",
        heap_size / (1024 * 1024)
    );
    frame_alloc::test();
}

pub fn phys_to_virt(address: u64) -> u64 {
    address
        .checked_add(OFFSET.load(Ordering::Acquire))
        .expect("mm: physical-to-virtual address overflow")
}

/// Translate a virtual address in the active address space to a physical one.
///
/// The architecture backend handles the HHDM fast path and, for non-HHDM
/// addresses, walks the active hardware page table. `None` means the address
/// is not mapped in the current address space.
pub fn virt_to_phys(address: u64) -> Option<u64> {
    crate::arch::memory::virt_to_phys(address)
}

pub(crate) fn hhdm_virt_to_phys(address: u64) -> Option<u64> {
    let physical = address.checked_sub(OFFSET.load(Ordering::Acquire))?;
    (physical < HHDM_PHYSICAL_LIMIT.load(Ordering::Acquire)).then_some(physical)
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

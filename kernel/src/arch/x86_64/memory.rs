use x86_64::addr::{PhysAddr, VirtAddr};
use x86_64::registers::control::Cr3;
use x86_64::structures::paging::{
    Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size2MiB, Size4KiB,
    Translate, mapper::FlagUpdateError,
};

use crate::arch::x86_64::paging::X86FrameAllocator;
use crate::mm::dma::{MmioError, PageRange};
use crate::mm::frame_alloc::PAGE_SIZE;

/// Initialize the architecture-independent Limine memory allocator for x86_64.
pub fn init() {
    crate::mm::init();
}

/// Translate an address through the active x86_64 page table.
pub fn virt_to_phys(address: u64) -> Option<u64> {
    if let Some(physical) = crate::mm::hhdm_virt_to_phys(address) {
        return Some(physical);
    }

    let root = Cr3::read().0.start_address().as_u64();
    let root = crate::mm::phys_to_virt(root) as *mut PageTable;
    let mapper =
        unsafe { OffsetPageTable::new(&mut *root, VirtAddr::new(crate::mm::phys_to_virt(0))) };
    mapper
        .translate_addr(VirtAddr::try_new(address).ok()?)
        .map(|physical| physical.as_u64())
}

/// Mark an HHDM mapping for a device register range uncacheable.
///
/// # Safety
///
/// `range` must describe device MMIO, not ordinary RAM. Changing the cache
/// attributes of a huge HHDM mapping also affects the entire containing 2 MiB
/// page.
pub(crate) unsafe fn map_uncached_mmio(range: PageRange) -> Result<u64, MmioError> {
    let mut mapper = unsafe {
        OffsetPageTable::new(
            &mut *(crate::mm::phys_to_virt(Cr3::read().0.start_address().as_u64())
                as *mut PageTable),
            VirtAddr::new(crate::mm::phys_to_virt(0)),
        )
    };
    let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_CACHE;
    for page_index in 0..range.pages {
        let physical_address = range.base + page_index as u64 * PAGE_SIZE as u64;
        let virtual_address = crate::mm::phys_to_virt(physical_address);
        let page = Page::<Size4KiB>::containing_address(VirtAddr::new(virtual_address));
        match unsafe { mapper.update_flags(page, flags) } {
            Ok(flush) => flush.flush(),
            // Limine commonly maps the HHDM with 2 MiB pages. A 4 KiB flag
            // update cannot split one, so update its containing huge page.
            Err(FlagUpdateError::ParentEntryHugePage) => {
                let huge = Page::<Size2MiB>::containing_address(VirtAddr::new(virtual_address));
                unsafe { mapper.update_flags(huge, flags) }
                    .map_err(|_| MmioError::MappingMissing)?
                    .flush();
            }
            Err(FlagUpdateError::PageNotMapped) => unsafe {
                mapper
                    .map_to(
                        page,
                        PhysFrame::containing_address(PhysAddr::new(physical_address)),
                        flags,
                        &mut X86FrameAllocator,
                    )
                    .map_err(|_| MmioError::MappingMissing)?
                    .flush();
            },
        }
    }
    Ok(crate::mm::phys_to_virt(range.base + range.offset as u64))
}

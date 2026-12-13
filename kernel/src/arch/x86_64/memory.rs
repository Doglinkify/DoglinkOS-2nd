use x86_64::addr::VirtAddr;
use x86_64::registers::control::Cr3;
use x86_64::structures::paging::{OffsetPageTable, PageTable, Translate};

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

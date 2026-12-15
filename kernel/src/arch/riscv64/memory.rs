/// Initialize the architecture-independent Limine memory allocator for RISC-V.
pub fn init() {
    crate::mm::init();
    heap_test();
}

/// Map a device range into a dedicated kernel virtual window as RISC-V I/O
/// memory.  The Limine HHDM is RAM-only on the RISC-V boot path, so an MMIO
/// physical address must not be assumed to be HHDM-mapped.
///
/// # Safety
///
/// `range` must identify device MMIO. The returned mapping must remain alive
/// while the device is accessed; page-table frames are intentionally retained
/// for the kernel lifetime.
pub(crate) unsafe fn map_uncached_mmio(
    range: crate::mm::dma::PageRange,
) -> Result<u64, crate::mm::dma::MmioError> {
    const PTE_VALID: u64 = 1;
    const PTE_READ: u64 = 1 << 1;
    const PTE_WRITE: u64 = 1 << 2;
    const PTE_EXECUTE: u64 = 1 << 3;
    const PTE_ACCESSED: u64 = 1 << 6;
    const PTE_DIRTY: u64 = 1 << 7;
    const PTE_PBMT_IO: u64 = 0b10 << 61;
    const PPN_MASK: u64 = (1 << 44) - 1;
    const PAGE_SIZE: u64 = crate::mm::frame_alloc::PAGE_SIZE as u64;
    const MMIO_BASE: u64 = 0xffff_ffc0_0000_0000;
    static NEXT_MMIO: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(MMIO_BASE);

    let satp = read_satp();
    let levels = match satp >> 60 {
        8 => 3,
        9 => 4,
        10 => 5,
        _ => return Err(crate::mm::dma::MmioError::MappingMissing),
    };
    let virtual_bits = 12 + levels * 9;
    let size = (range.pages as u64)
        .checked_mul(PAGE_SIZE)
        .ok_or(crate::mm::dma::MmioError::AddressOverflow)?;
    let virtual_base = NEXT_MMIO.fetch_add(size, core::sync::atomic::Ordering::Relaxed);
    if virtual_base.checked_add(size - 1).is_none()
        || !is_canonical(virtual_base, virtual_bits)
        || !is_canonical(virtual_base + size - 1, virtual_bits)
    {
        return Err(crate::mm::dma::MmioError::AddressOverflow);
    }

    for page_index in 0..range.pages {
        let virtual_address = virtual_base + page_index as u64 * PAGE_SIZE;
        let physical_address = range.base + page_index as u64 * PAGE_SIZE;
        let mut table = (satp & PPN_MASK) << 12;

        for level in (1..levels).rev() {
            let index = (virtual_address >> (12 + level * 9)) & 0x1ff;
            let entry_address = crate::mm::phys_to_virt(table + index * 8);
            let mut entry = unsafe { core::ptr::read_volatile(entry_address as *const u64) };
            if entry & PTE_VALID == 0 {
                let child = crate::mm::frame_alloc::alloc_physical_page()
                    .ok_or(crate::mm::dma::MmioError::MappingMissing)?;
                unsafe {
                    core::ptr::write_bytes(
                        crate::mm::phys_to_virt(child) as *mut u8,
                        0,
                        PAGE_SIZE as usize,
                    );
                }
                entry = (child >> 12) << 10 | PTE_VALID;
                unsafe { core::ptr::write_volatile(entry_address as *mut u64, entry) };
            } else if entry & (PTE_READ | PTE_WRITE | PTE_EXECUTE) != 0 {
                return Err(crate::mm::dma::MmioError::MappingMissing);
            }
            table = ((entry >> 10) & PPN_MASK) << 12;
        }

        let index = (virtual_address >> 12) & 0x1ff;
        let entry_address = crate::mm::phys_to_virt(table + index * 8);
        let old = unsafe { core::ptr::read_volatile(entry_address as *const u64) };
        if old & PTE_VALID != 0 {
            return Err(crate::mm::dma::MmioError::MappingMissing);
        }
        let leaf = ((physical_address >> 12) << 10)
            | PTE_PBMT_IO
            | PTE_DIRTY
            | PTE_ACCESSED
            | PTE_READ
            | PTE_WRITE
            | PTE_VALID;
        unsafe { core::ptr::write_volatile(entry_address as *mut u64, leaf) };
    }

    unsafe { core::arch::asm!("sfence.vma", options(nostack)) };
    Ok(virtual_base)
}

/// Translate an address through the active RISC-V page table.
///
/// Sv39, Sv48, and Sv57 use the same 512-entry page-table format, differing
/// only in the number of levels encoded by `satp`.
pub fn virt_to_phys(address: u64) -> Option<u64> {
    if let Some(physical) = crate::mm::hhdm_virt_to_phys(address) {
        return Some(physical);
    }

    let satp = read_satp();
    let levels = match satp >> 60 {
        8 => 3,  // Sv39
        9 => 4,  // Sv48
        10 => 5, // Sv57
        _ => return None,
    };
    let virtual_bits = 12 + levels * 9;
    if !is_canonical(address, virtual_bits) {
        return None;
    }

    let mut table = (satp & ((1 << 44) - 1)) << 12;
    for level in (0..levels).rev() {
        let index = (address >> (12 + level * 9)) & 0x1ff;
        let entry = unsafe {
            core::ptr::read_volatile(
                (crate::mm::phys_to_virt(table) + index * core::mem::size_of::<u64>() as u64)
                    as *const u64,
            )
        };
        let valid = entry & 1 != 0;
        let readable = entry & (1 << 1) != 0;
        let writable = entry & (1 << 2) != 0;
        let executable = entry & (1 << 3) != 0;
        if !valid || (writable && !readable) {
            return None;
        }

        let physical_page = (entry >> 10) << 12;
        if readable || executable {
            let page_shift = 12 + level * 9;
            if level > 0 && (physical_page & ((1_u64 << page_shift) - 1)) != 0 {
                return None;
            }
            return physical_page.checked_add(address & ((1_u64 << page_shift) - 1));
        }
        table = physical_page;
    }
    None
}

fn is_canonical(address: u64, virtual_bits: u32) -> bool {
    let sign_bit = 1_u64 << (virtual_bits - 1);
    let upper_mask = !((1_u64 << virtual_bits) - 1);
    if address & sign_bit == 0 {
        address & upper_mask == 0
    } else {
        address & upper_mask == upper_mask
    }
}

fn read_satp() -> u64 {
    let satp: u64;
    unsafe {
        core::arch::asm!("csrr {satp}, satp", satp = out(reg) satp, options(nomem, nostack));
    }
    satp
}

fn heap_test() {
    use alloc::alloc::{alloc, dealloc};
    use core::alloc::Layout;

    let layout = Layout::from_size_align(64, 16).unwrap();
    let address = unsafe { alloc(layout) };
    assert!(!address.is_null(), "mm: heap allocation test failed");
    unsafe {
        address.write_bytes(0xa5, layout.size());
        dealloc(address, layout);
    }
    crate::println!("[DEBUG] mm: heap allocation/free test passed");
}

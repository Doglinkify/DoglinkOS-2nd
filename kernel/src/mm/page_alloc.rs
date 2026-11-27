//! x86_64 paging adapters over the architecture-neutral frame allocator.

use crate::mm::frame_alloc;
use crate::mm::phys_to_virt;
use x86_64::addr::PhysAddr;
use x86_64::registers::control::Cr2;
use x86_64::structures::idt::PageFaultErrorCode;
use x86_64::structures::paging::page::Page;
use x86_64::structures::paging::{
    FrameAllocator, FrameDeallocator, Mapper, PageTableFlags, PhysFrame, Size4KiB,
};

pub use crate::mm::frame_alloc::{
    PAGE_SIZE, alloc_physical_page, dealloc_physical_page, find_aligned_continuous_mem,
    find_continuous_mem, page_decref, page_getref, page_incref, test,
};

pub fn dealloc_continuous_mem(address: u64, count: usize) {
    for page in 0..count {
        frame_alloc::dealloc_physical_page(address + (page * PAGE_SIZE) as u64);
    }
}

pub struct DLOSFrameAllocator;

unsafe impl FrameAllocator<Size4KiB> for DLOSFrameAllocator {
    fn allocate_frame(&mut self) -> Option<PhysFrame<Size4KiB>> {
        frame_alloc::alloc_physical_page()
            .and_then(|address| PhysFrame::from_start_address(PhysAddr::new(address)).ok())
    }
}

pub struct DLOSFrameDeallocator;

impl FrameDeallocator<Size4KiB> for DLOSFrameDeallocator {
    unsafe fn deallocate_frame(&mut self, frame: PhysFrame<Size4KiB>) {
        frame_alloc::dealloc_physical_page(frame.start_address().as_u64());
    }
}

pub fn do_user_page_fault(ip: x86_64::VirtAddr, code: PageFaultErrorCode) {
    let addr = Cr2::read().unwrap();
    if is_write_protection_fault(code) {
        resolve_current_user_cow_fault();
        return;
    }

    let page = Page::<Size4KiB>::containing_address(addr);
    let current = crate::task::sched::CURRENT_TASK_ID.load(core::sync::atomic::Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    let task = tasks[current].as_mut().unwrap();
    let pgt = &mut task.page_table;
    if within_stack_range(addr) || addr.as_u64() < task.brk {
        let new_page_pa = frame_alloc::alloc_physical_page().expect("mm: out of physical pages");
        frame_alloc::page_incref(new_page_pa);
        unsafe {
            pgt.map_to(
                page,
                PhysFrame::from_start_address(PhysAddr::new(new_page_pa)).unwrap(),
                PageTableFlags::PRESENT
                    | PageTableFlags::WRITABLE
                    | PageTableFlags::USER_ACCESSIBLE,
                &mut DLOSFrameAllocator,
            )
            .unwrap()
            .flush();
            core::ptr::write_bytes(phys_to_virt(new_page_pa) as *mut u8, 0, PAGE_SIZE);
        }
    } else {
        panic!("unrecoverable user page fault, addr: {addr:?}, code: {code:?}, ip: {ip:?}");
    }
}

/// Handle a Ring0 page fault.
///
/// Kernel code may write through a user pointer, which can trigger CoW after
/// `fork`. This is the only recoverable Ring0 fault. It must not fall back to
/// demand paging because an unmapped user address is a kernel bug.
pub fn do_kernel_page_fault(ip: x86_64::VirtAddr, code: PageFaultErrorCode) {
    let addr = Cr2::read().unwrap();
    if !is_write_protection_fault(code) {
        panic!("unrecoverable kernel page fault, addr: {addr:?}, code: {code:?}, ip: {ip:?}");
    }
    resolve_current_user_cow_fault();
}

fn is_write_protection_fault(code: PageFaultErrorCode) -> bool {
    code.contains(PageFaultErrorCode::PROTECTION_VIOLATION | PageFaultErrorCode::CAUSED_BY_WRITE)
}

fn resolve_current_user_cow_fault() {
    let addr = Cr2::read().unwrap();
    let page = Page::<Size4KiB>::containing_address(addr);
    let current = crate::task::sched::CURRENT_TASK_ID.load(core::sync::atomic::Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    let task = tasks[current].as_mut().unwrap();
    let pgt = &mut task.page_table;
    let old_page_pa = pgt.translate_page(page).unwrap().start_address().as_u64();
    let writable_user_flags =
        PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE;

    if frame_alloc::page_getref(old_page_pa) > 1 {
        let new_page_pa = frame_alloc::alloc_physical_page().expect("mm: out of physical pages");
        unsafe {
            core::ptr::copy_nonoverlapping(
                phys_to_virt(old_page_pa) as *const u8,
                phys_to_virt(new_page_pa) as *mut u8,
                PAGE_SIZE,
            );
            frame_alloc::page_decref(old_page_pa);
            pgt.unmap(page).unwrap().1.flush();
            pgt.map_to(
                page,
                PhysFrame::from_start_address(PhysAddr::new(new_page_pa)).unwrap(),
                writable_user_flags,
                &mut DLOSFrameAllocator,
            )
            .unwrap()
            .flush();
            frame_alloc::page_incref(new_page_pa);
        }
    } else {
        unsafe {
            pgt.update_flags(page, writable_user_flags).unwrap().flush();
        }
    }
}

fn within_stack_range(addr: x86_64::VirtAddr) -> bool {
    const STACK_BEGIN: u64 = 1 << 47;
    const STACK_END: u64 = STACK_BEGIN - (1 << 23);
    (STACK_END..STACK_BEGIN).contains(&addr.as_u64())
}

use core::sync::atomic::Ordering;
use spin::Lazy;
use x86_64::PrivilegeLevel;
use x86_64::addr::{PhysAddr, VirtAddr};
use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::registers::model_specific::FsBase;
use x86_64::registers::segmentation::{CS, DS, ES, SS, Segment, SegmentSelector};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable};
use x86_64::structures::paging::frame::PhysFrame;
use x86_64::structures::paging::mapper::OffsetPageTable;
use x86_64::structures::paging::{Mapper, Page, PageTable, PageTableFlags, Size4KiB, Translate};
use x86_64::structures::tss::TaskStateSegment;

use crate::mm::phys_to_virt;

#[derive(Default, Copy, Clone, Debug)]
#[repr(C)]
pub struct ProcessContext {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

const _: () = assert!(core::mem::size_of::<ProcessContext>() == 160);

pub type ArchPageTable<'a> = OffsetPageTable<'a>;
pub type ArchFpuState = [u128; 32];
pub type ArchTls = VirtAddr;

pub fn new_task_0_page_table() -> ArchPageTable<'static> {
    let pa = crate::mm::frame_alloc::alloc_physical_page().unwrap();
    let va = crate::mm::phys_to_virt(pa);

    let table = unsafe { &mut *(va as *mut PageTable) };

    let kernel = unsafe {
        &mut *(crate::mm::phys_to_virt(ORIGINAL_KERNEL_ADDRESS_SPACE.0.start_address().as_u64())
            as *mut PageTable)
    };

    r_copy(kernel, table, 4, false, false);

    unsafe { OffsetPageTable::new(table, VirtAddr::new_truncate(crate::mm::phys_to_virt(0))) }
}

pub fn clone_page_table(page_table: &mut ArchPageTable<'_>) -> ArchPageTable<'static> {
    let pa = crate::mm::frame_alloc::alloc_physical_page().unwrap();
    let va = crate::mm::phys_to_virt(pa);

    let table = unsafe { &mut *(va as *mut PageTable) };
    let source = page_table.level_4_table_mut();

    r_copy(source, table, 4, true, false);

    unsafe { OffsetPageTable::new(table, VirtAddr::new_truncate(crate::mm::phys_to_virt(0))) }
}

fn r_copy(
    src_table: &mut PageTable,
    dest_table: &mut PageTable,
    level: u8,
    copying_process: bool,
    is_user_page: bool,
) {
    dest_table.zero();

    for (index, entry) in src_table.iter_mut().enumerate() {
        if !entry.flags().contains(PageTableFlags::PRESENT) {
            continue;
        }

        if level == 1 || entry.flags().contains(PageTableFlags::HUGE_PAGE) {
            let mut flags = entry.flags();

            if is_user_page {
                crate::mm::frame_alloc::page_incref(entry.addr().as_u64());

                if copying_process {
                    flags.remove(PageTableFlags::WRITABLE);
                    entry.set_flags(flags);
                }
            }

            flags.insert(PageTableFlags::USER_ACCESSIBLE);

            dest_table[index].set_addr(entry.addr(), flags);

            continue;
        }

        let new_addr = entry.addr().as_u64();

        let new_table_pa = crate::mm::frame_alloc::alloc_physical_page()
            .expect("task: unable to allocate page table");

        let new_table_va = crate::mm::phys_to_virt(new_table_pa);

        let mut flags = entry.flags();
        flags.insert(PageTableFlags::USER_ACCESSIBLE);

        dest_table[index].set_addr(PhysAddr::new(new_table_pa), flags);

        let new_table = unsafe { &mut *(new_table_va as *mut PageTable) };

        let new_src = unsafe { &mut *(crate::mm::phys_to_virt(new_addr) as *mut PageTable) };

        if level == 4 {
            r_copy(new_src, new_table, level - 1, copying_process, index < 256);
        } else {
            r_copy(new_src, new_table, level - 1, copying_process, is_user_page);
        }
    }
}

pub fn free_page_table(page_table: &mut ArchPageTable<'_>, user_only: bool) {
    let root = page_table.level_4_table_mut();
    r_free(root, 4, user_only, false);
    if !user_only {
        let root_physical = root as *const _ as u64 - crate::mm::phys_to_virt(0);
        crate::mm::frame_alloc::dealloc_physical_page(root_physical);
    }
}

fn r_free(target_table: &mut PageTable, level: u8, user_only: bool, is_user_page: bool) {
    let range = if level == 4 && user_only {
        0..256
    } else {
        0..512
    };
    for idx in range {
        let entry = &mut target_table[idx];
        if !entry.flags().contains(PageTableFlags::PRESENT) {
            continue;
        }
        if level == 1 || entry.flags().contains(PageTableFlags::HUGE_PAGE) {
            if !user_only || is_user_page {
                // when user_only is set,  only use page_decref on user pages
                let addr = entry.addr().as_u64();
                entry.set_unused();
                if is_user_page {
                    crate::mm::frame_alloc::page_decref(addr);
                    if crate::mm::frame_alloc::page_getref(addr) == 0 {
                        //crate::println!("[DEBUG] will call dealloc_physical_page on 0x{:x}", addr);
                        crate::mm::frame_alloc::dealloc_physical_page(addr);
                    }
                }
            }
            continue;
        }
        let target_is_user_page = if level == 4 { idx < 256 } else { is_user_page };
        if !user_only || target_is_user_page {
            let new_pa = entry.addr().as_u64();
            let new_target = unsafe { &mut *(phys_to_virt(new_pa) as *mut PageTable) };
            r_free(new_target, level - 1, user_only, target_is_user_page);
            entry.set_unused(); // fuck. i forgot this before
            crate::mm::frame_alloc::dealloc_physical_page(new_pa);
        }
        // fuck. the above set_unused() line was written here
    }
}

pub fn map_user_page(page_table: &mut ArchPageTable<'_>, va: u64, pa: u64, writable: bool) {
    let page = Page::<Size4KiB>::containing_address(VirtAddr::new(va));
    let flags = PageTableFlags::PRESENT
        | PageTableFlags::USER_ACCESSIBLE
        | if writable {
            PageTableFlags::WRITABLE
        } else {
            PageTableFlags::empty()
        };
    unsafe {
        page_table
            .map_to(
                page,
                PhysFrame::containing_address(PhysAddr::new(pa)),
                flags,
                &mut crate::arch::x86_64::paging::X86FrameAllocator,
            )
            .expect("task: unable to map user page")
            .flush();
    }
    crate::mm::frame_alloc::page_incref(pa);
}
pub fn prepare_task_0_bootstrap(process: &mut crate::task::process::Process<'_>) {
    process.context = ProcessContext::default();
    process.context.rip = idle_main as *const () as usize as u64;
    process.context.rsp = process.trap_stack_top & !0xf;
    process.context.cs = SegmentSelector::new(1, PrivilegeLevel::Ring0).0 as u64;
    process.context.ss = SegmentSelector::new(2, PrivilegeLevel::Ring0).0 as u64;
    // Bit 1 is architecturally reserved and must be set in an IRET frame;
    // bit 9 enables interrupts once idle_main is entered.
    process.context.rflags = (1 << 1) | (1 << 9);
}

pub extern "C" fn idle_main() -> ! {
    x86_64::instructions::interrupts::enable();
    loop {
        crate::xhci::poll();
        if crate::vfs::has_cmdline_flag("ps2_poll") {
            crate::arch::inputdev::poll_once();
        } else {
            x86_64::instructions::hlt();
        }
    }
}
pub const USER_STACK_TOP: u64 = (1 << 47) - 4096;
pub fn allocate_trap_stack() -> u64 {
    let pa = crate::mm::frame_alloc::find_continuous_mem(4).expect("task: trap stack");
    crate::mm::phys_to_virt(pa + 4 * crate::mm::frame_alloc::PAGE_SIZE as u64)
}
pub fn user_physical_address(page_table: &ArchPageTable<'_>, va: u64) -> Option<u64> {
    page_table
        .translate_addr(VirtAddr::new(va))
        .map(|address| address.as_u64())
}

unsafe fn force_user_accessible(table: &mut PageTable, level: usize) {
    for index in 0..512 {
        let entry = &mut table[index];
        if entry.is_unused() {
            continue;
        }
        entry.set_flags(entry.flags() | PageTableFlags::USER_ACCESSIBLE);
        if level > 1 && !entry.flags().contains(PageTableFlags::HUGE_PAGE) {
            let child = crate::mm::phys_to_virt(entry.addr().as_u64()) as *mut PageTable;
            unsafe { force_user_accessible(&mut *child, level - 1) };
        }
    }
}
pub fn initialize_exec_context(context: &mut ProcessContext, entry: u64, stack: u64) {
    context.rip = entry;
    context.rsp = stack;
    context.cs = SegmentSelector::new(3, PrivilegeLevel::Ring3).0 as u64;
    context.ss = SegmentSelector::new(4, PrivilegeLevel::Ring3).0 as u64;
    context.rflags = (1 << 1) | (1 << 9);
}
pub fn set_fork_return(parent: &mut ProcessContext, child: &mut ProcessContext, pid: usize) {
    parent.rcx = pid as u64;
    child.rcx = 0;
}
pub fn set_tls(value: u64) {
    FsBase::write(VirtAddr::new(value));
}
pub fn set_ring0_return(context: &mut ProcessContext) {
    context.cs = SegmentSelector::new(1, PrivilegeLevel::Ring0).0 as u64;
    context.ss = SegmentSelector::new(2, PrivilegeLevel::Ring0).0 as u64;
}
pub type OriginalKernelAddressSpace = (PhysFrame, Cr3Flags);

pub static ORIGINAL_KERNEL_ADDRESS_SPACE: Lazy<OriginalKernelAddressSpace> = Lazy::new(Cr3::read);

static TSS: Lazy<TaskStateSegment> = Lazy::new(|| {
    let mut tss = TaskStateSegment::new();
    let rsp0_pa = crate::mm::frame_alloc::find_continuous_mem(16)
        .expect("task: unable to reserve kernel stack")
        + 0x10000;
    tss.privilege_stack_table[0] = VirtAddr::new(crate::mm::phys_to_virt(rsp0_pa));
    tss
});

static GDT: Lazy<GlobalDescriptorTable> = Lazy::new(|| {
    let mut gdt = GlobalDescriptorTable::new();
    gdt.append(Descriptor::kernel_code_segment());
    gdt.append(Descriptor::kernel_data_segment());
    gdt.append(Descriptor::user_code_segment());
    gdt.append(Descriptor::user_data_segment());
    gdt.append(Descriptor::tss_segment(&TSS));
    gdt
});

/// Initialize x86 privilege-transition state before installing the IDT.
///
/// The GDT/TSS must be installed exactly once: the TSS descriptor becomes
/// busy after `ltr`, so this is intentionally not part of process creation.
pub fn init_privilege_transition_cpu() {
    GDT.load();
    unsafe {
        CS::set_reg(SegmentSelector::new(1, PrivilegeLevel::Ring0));
        DS::set_reg(SegmentSelector::new(2, PrivilegeLevel::Ring0));
        SS::set_reg(SegmentSelector::new(2, PrivilegeLevel::Ring0));
        ES::set_reg(SegmentSelector::new(2, PrivilegeLevel::Ring0));
        x86_64::instructions::tables::load_tss(SegmentSelector::new(5, PrivilegeLevel::Ring0));
    }
}

pub fn activate_address_space(page_table: &ArchPageTable<'_>) {
    let flags = Cr3::read().1;
    let root = page_table.level_4_table() as *const _ as u64;
    let frame =
        PhysFrame::from_start_address(PhysAddr::new(root - crate::mm::phys_to_virt(0))).unwrap();
    unsafe { Cr3::write(frame, flags) };
}

pub fn activate_original_kernel_address_space() {
    unsafe {
        Cr3::write(
            ORIGINAL_KERNEL_ADDRESS_SPACE.0,
            ORIGINAL_KERNEL_ADDRESS_SPACE.1,
        )
    };
}

pub fn enter_task_0() -> ! {
    let context = crate::task::process::TASKS.lock()[0]
        .as_ref()
        .expect("task: task 0 is missing")
        .context;

    unsafe {
        x86_64::instructions::interrupts::disable();
        core::arch::asm!(
            "mov rsp, {stack}",
            "jmp {rip}",
            stack = in(reg) context.rsp,
            rip = in(reg) context.rip,
            options(noreturn),
        );
    }
}

pub fn switch_context(context: &mut ProcessContext, next: usize, current_process_exited: bool) {
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();

    if !current_process_exited {
        let cur = tasks[current].as_mut().unwrap();
        cur.context = *context;
        cur.fs = FsBase::read().as_u64();
        unsafe {
            core::arch::x86_64::_fxsave64((&mut cur.fpu_state) as *mut _ as *mut u8);
        }
    }

    let next_page_table = &tasks[next].as_ref().unwrap().page_table;
    activate_address_space(next_page_table);

    let nxt = tasks[next].as_ref().unwrap();
    *context = nxt.context;
    FsBase::write(VirtAddr::new(nxt.fs));
    unsafe {
        core::arch::x86_64::_fxrstor64((&nxt.fpu_state) as *const _ as *const u8);
    }
    crate::task::sched::CURRENT_TASK_ID.store(next, Ordering::Relaxed);
}

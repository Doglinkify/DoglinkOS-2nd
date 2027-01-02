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
    let table = unsafe { &mut *(va as *mut x86_64::structures::paging::page_table::PageTable) };
    let kernel = unsafe {
        &mut *(crate::mm::phys_to_virt(ORIGINAL_KERNEL_ADDRESS_SPACE.0.start_address().as_u64())
            as *mut x86_64::structures::paging::page_table::PageTable)
    };
    for (d, s) in table.iter_mut().zip(kernel.iter()) {
        *d = s.clone();
    }
    unsafe {
        force_user_accessible(table, 4);
        OffsetPageTable::new(table, VirtAddr::new_truncate(crate::mm::phys_to_virt(0)))
    }
}
pub fn clone_page_table(page_table: &mut ArchPageTable<'_>) -> ArchPageTable<'static> {
    let mut child = new_task_0_page_table();
    let root = page_table.level_4_table();
    clone_user_table(root, 4, 0, &mut child);
    child
}

/// Copy the user address space into a fresh page table. Kernel mappings are
/// already installed by `new_task_0_page_table`; user pages are copied rather
/// than shared until x86_64 fork has complete CoW permission handling.
fn clone_user_table(
    source: &PageTable,
    level: u8,
    base: u64,
    destination: &mut ArchPageTable<'static>,
) {
    const ENTRIES: u64 = 512;
    const PAGE_SIZE: u64 = crate::mm::frame_alloc::PAGE_SIZE as u64;
    let span = PAGE_SIZE << (9 * (level - 1));

    for index in 0..ENTRIES {
        let va = base + index * span;
        if va >= (1 << 47) {
            break;
        }
        let entry = &source[index as usize];
        if entry.is_unused() {
            continue;
        }

        if level == 1 {
            let old_pa = entry.addr().as_u64();
            let new_pa = crate::mm::frame_alloc::alloc_physical_page()
                .expect("task: unable to copy fork page");
            unsafe {
                core::ptr::copy_nonoverlapping(
                    crate::mm::phys_to_virt(old_pa) as *const u8,
                    crate::mm::phys_to_virt(new_pa) as *mut u8,
                    crate::mm::frame_alloc::PAGE_SIZE,
                );
            }
            map_user_page(destination, va, new_pa, true);
        } else {
            let child =
                unsafe { &*(crate::mm::phys_to_virt(entry.addr().as_u64()) as *const PageTable) };
            clone_user_table(child, level - 1, va, destination);
        }
    }
}
pub fn free_page_table(_page_table: &mut ArchPageTable<'_>, _user_only: bool) {}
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

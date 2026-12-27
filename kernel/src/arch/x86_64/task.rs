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

pub type ArchPageTable<'a> = OffsetPageTable<'a>;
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

pub fn enter_task_0() {
    unsafe {
        x86_64::instructions::interrupts::enable();
        DS::set_reg(SegmentSelector::new(4, PrivilegeLevel::Ring3));
        ES::set_reg(SegmentSelector::new(4, PrivilegeLevel::Ring3));
        core::arch::asm!(
            "mov rax, rsp",
            "push 0x23",
            "push rax",
            "pushfq",
            "push 0x1b",
            "lea rax, [rip + 2f]",
            "push rax",
            "iretq",
            "2:",
            out("rax") _,
        );
    }
}

pub fn switch_context(context: &mut ProcessContext, next: usize, current_process_exited: bool) {
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();

    if !current_process_exited {
        let cur = tasks[current].as_mut().unwrap();
        cur.context = *context;
        cur.fs = FsBase::read();
        unsafe {
            core::arch::x86_64::_fxsave64((&mut cur.fpu_state) as *mut _ as *mut u8);
        }
    }

    let next_page_table = &tasks[next].as_ref().unwrap().page_table;
    activate_address_space(next_page_table);

    let nxt = tasks[next].as_ref().unwrap();
    *context = nxt.context;
    FsBase::write(nxt.fs);
    unsafe {
        core::arch::x86_64::_fxrstor64((&nxt.fpu_state) as *const _ as *const u8);
    }
    crate::task::sched::CURRENT_TASK_ID.store(next, Ordering::Relaxed);
}

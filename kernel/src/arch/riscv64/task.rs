//! RISC-V task architecture glue.
//!
//! `ProcessContext` is the trap frame saved by `riscv64_trap_entry`.  Its
//! general-register portion deliberately retains the entry assembly's original
//! 256-byte slot layout.  `sepc` and `sstatus` follow it: all 31 writable GPRs
//! consume 248 bytes, so both CSRs cannot fit in the original save area.

use core::marker::PhantomData;
use core::mem::{offset_of, size_of};
use spin::Lazy;

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ProcessContext {
    pub ra: u64,
    pub sp: u64,
    pub gp: u64,
    pub tp: u64,
    pub t0: u64,
    pub t1: u64,
    pub t2: u64,
    pub s0: u64,
    pub s1: u64,
    pub a0: u64,
    pub a1: u64,
    pub a2: u64,
    pub a3: u64,
    pub a4: u64,
    pub a5: u64,
    pub a6: u64,
    pub a7: u64,
    pub s2: u64,
    pub s3: u64,
    pub s4: u64,
    pub s5: u64,
    pub s6: u64,
    pub s7: u64,
    pub s8: u64,
    pub s9: u64,
    pub s10: u64,
    pub s11: u64,
    pub t3: u64,
    pub t4: u64,
    pub t5: u64,
    pub t6: u64,
    // Keeps the historical 256-byte GPR save region intact. The assembly does
    // not assign this slot because x0 is hard-wired to zero.
    _reserved: u64,
    pub sepc: u64,
    pub sstatus: u64,
}

impl ProcessContext {
    pub const RA_OFFSET: usize = offset_of!(Self, ra);
    pub const SP_OFFSET: usize = offset_of!(Self, sp);
    pub const GP_OFFSET: usize = offset_of!(Self, gp);
    pub const TP_OFFSET: usize = offset_of!(Self, tp);
    pub const T0_OFFSET: usize = offset_of!(Self, t0);
    pub const A0_OFFSET: usize = offset_of!(Self, a0);
    pub const A7_OFFSET: usize = offset_of!(Self, a7);
    pub const T6_OFFSET: usize = offset_of!(Self, t6);
    pub const SEPC_OFFSET: usize = offset_of!(Self, sepc);
    pub const SSTATUS_OFFSET: usize = offset_of!(Self, sstatus);
}

const _: () = {
    assert!(ProcessContext::RA_OFFSET == 0);
    assert!(ProcessContext::SP_OFFSET == 8);
    assert!(ProcessContext::GP_OFFSET == 16);
    assert!(ProcessContext::TP_OFFSET == 24);
    assert!(ProcessContext::T0_OFFSET == 32);
    assert!(ProcessContext::A0_OFFSET == 72);
    assert!(ProcessContext::A7_OFFSET == 128);
    assert!(ProcessContext::T6_OFFSET == 240);
    assert!(ProcessContext::SEPC_OFFSET == 256);
    assert!(ProcessContext::SSTATUS_OFFSET == 264);
    assert!(size_of::<ProcessContext>() == 272);
};

const PAGE_SIZE: usize = crate::mm::frame_alloc::PAGE_SIZE;
const PTE_VALID: u64 = 1;
const PTE_READ: u64 = 1 << 1;
const PTE_WRITE: u64 = 1 << 2;
const PTE_EXECUTE: u64 = 1 << 3;
const PTE_USER: u64 = 1 << 4;
const PTE_ACCESSED: u64 = 1 << 6;
const PTE_DIRTY: u64 = 1 << 7;
const PTE_PPN_MASK: u64 = (1 << 44) - 1;
const SATP_MODE_MASK: u64 = 0xf << 60;
const SATP_PPN_MASK: u64 = (1 << 44) - 1;

/// The page-table root and paging mode installed by Limine before tasks are
/// created. It remains valid for the kernel lifetime and is selected before
/// destroying an exiting task's private page table.
pub type OriginalKernelAddressSpace = u64;
pub static ORIGINAL_KERNEL_ADDRESS_SPACE: Lazy<OriginalKernelAddressSpace> = Lazy::new(read_satp);

/// A RISC-V address space rooted at a physical Sv39/Sv48/Sv57 page-table page.
///
/// Every task gets a distinct root. Kernel root entries are copied from the
/// Limine address space; user subtrees are independently allocated and their
/// leaf frames are copied on fork until write-fault handling is available.
pub struct ArchPageTable<'a> {
    root: u64,
    levels: u8,
    _lifetime: PhantomData<&'a mut u64>,
}

impl ArchPageTable<'_> {
    /// Create task 0's private root from the currently installed kernel table.
    pub fn new_task_0() -> Self {
        let satp = *ORIGINAL_KERNEL_ADDRESS_SPACE;
        let levels = levels_from_satp(satp);
        let root = allocate_table();
        let kernel_root = table(satp_root(satp));
        let destination = table(root);

        // User VAs occupy the low half of every supported RISC-V canonical
        // layout. Copying only the high half preserves kernel/HHDM mappings
        // without exposing Limine's lower-half mappings to user tasks.
        for index in 256..512 {
            let entry = unsafe { *kernel_root.add(index) };
            if entry & PTE_VALID == 0 {
                continue;
            }
            if is_leaf(entry) {
                unsafe { *destination.add(index) = task_kernel_leaf(entry) };
            } else {
                let child = clone_kernel_subtree(pte_address(entry), levels - 1);
                unsafe { *destination.add(index) = pte_for_table(child) };
            }
        }

        Self {
            root,
            levels,
            _lifetime: PhantomData,
        }
    }

    /// Clone user frames without changing the parent's page permissions.
    pub fn clone_for_fork(&self) -> ArchPageTable<'static> {
        let root = allocate_table();
        copy_tree(self.root, root, self.levels, false);
        ArchPageTable {
            root,
            levels: self.levels,
            _lifetime: PhantomData,
        }
    }

    /// Map a 4 KiB user page. ELF loading owns the newly allocated frame and
    /// must call this once before populating it through the HHDM.
    pub fn map_user_page(&mut self, virtual_address: u64, physical_address: u64, writable: bool) {
        assert_eq!(virtual_address as usize % PAGE_SIZE, 0);
        assert_eq!(physical_address as usize % PAGE_SIZE, 0);
        assert!(is_user_address(virtual_address, self.levels));

        let mut current = self.root;
        for level in (1..self.levels).rev() {
            let entry = unsafe { &mut *table(current).add(index(virtual_address, level)) };
            if *entry & PTE_VALID == 0 {
                *entry = pte_for_table(allocate_table());
            } else {
                assert_eq!(*entry & (PTE_READ | PTE_WRITE | PTE_EXECUTE), 0);
            }
            current = pte_address(*entry);
        }

        let entry = unsafe { &mut *table(current).add(index(virtual_address, 0)) };
        assert_eq!(*entry & PTE_VALID, 0, "task: user page already mapped");
        let permissions = PTE_VALID
            | PTE_READ
            | PTE_EXECUTE
            | PTE_USER
            | PTE_ACCESSED
            | if writable { PTE_WRITE | PTE_DIRTY } else { 0 };
        *entry = pte_for_leaf(physical_address, permissions);
        crate::mm::frame_alloc::page_incref(physical_address);
        sfence_vma();
    }

    pub fn map_exec_stack(&mut self) {
        for va in (USER_STACK_BOTTOM..USER_STACK_TOP).step_by(PAGE_SIZE) {
            let frame = crate::mm::frame_alloc::alloc_physical_page().expect("task: user stack");
            unsafe { core::ptr::write_bytes(table(frame).cast::<u8>(), 0, PAGE_SIZE) };
            self.map_user_page(va, frame, true);
        }
    }

    pub fn grow_heap(&mut self, old: u64, new: u64) -> bool {
        if old == 0 || new < old || new > USER_STACK_BOTTOM - PAGE_SIZE as u64 {
            return false;
        }
        let start = old.next_multiple_of(PAGE_SIZE as u64);
        let end = new.next_multiple_of(PAGE_SIZE as u64);
        let mut mapped_end = start;
        for va in (start..end).step_by(PAGE_SIZE) {
            let Some(frame) = crate::mm::frame_alloc::alloc_physical_page() else {
                for mapped in (start..mapped_end).step_by(PAGE_SIZE) {
                    let mut current = self.root;
                    for level in (1..self.levels).rev() {
                        current = pte_address(unsafe { *table(current).add(index(mapped, level)) });
                    }
                    let entry = unsafe { &mut *table(current).add(index(mapped, 0)) };
                    let physical = pte_address(*entry);
                    *entry = 0;
                    sfence_vma();
                    crate::mm::frame_alloc::page_decref(physical);
                    crate::mm::frame_alloc::dealloc_physical_page(physical);
                }
                return false;
            };
            unsafe { core::ptr::write_bytes(table(frame).cast::<u8>(), 0, PAGE_SIZE) };
            self.map_user_page(va, frame, true);
            mapped_end = va + PAGE_SIZE as u64;
        }
        true
    }

    /// Drop user mappings while keeping the kernel half of the private root.
    pub fn free_user_mappings(&mut self) {
        free_tree(self.root, self.levels, true, false);
        sfence_vma();
    }

    /// Drop all private page-table pages and user frames. The caller must have
    /// switched to `ORIGINAL_KERNEL_ADDRESS_SPACE` first when this is active.
    pub fn free_all(&mut self) {
        free_tree(self.root, self.levels, false, false);
        crate::mm::frame_alloc::dealloc_physical_page(self.root);
    }

    pub fn root_physical_address(&self) -> u64 {
        self.root
    }

    pub fn physical_address(&self, virtual_address: u64) -> Option<u64> {
        if !is_user_address(virtual_address, self.levels) {
            return None;
        }
        let mut current = self.root;
        for level in (1..self.levels).rev() {
            let entry = unsafe { *table(current).add(index(virtual_address, level)) };
            if entry & PTE_VALID == 0 || is_leaf(entry) {
                return None;
            }
            current = pte_address(entry);
        }
        let entry = unsafe { *table(current).add(index(virtual_address, 0)) };
        (entry & PTE_VALID != 0 && is_leaf(entry))
            .then_some(pte_address(entry) + (virtual_address & (PAGE_SIZE as u64 - 1)))
    }
}

pub type ArchFpuState = [u128; 32];
pub type ArchTls = u64;
pub fn new_task_0_page_table() -> ArchPageTable<'static> {
    ArchPageTable::new_task_0()
}
pub fn clone_page_table(page_table: &mut ArchPageTable<'_>) -> ArchPageTable<'static> {
    page_table.clone_for_fork()
}
pub fn free_page_table(page_table: &mut ArchPageTable<'_>, user_only: bool) {
    if user_only {
        page_table.free_user_mappings();
    } else {
        activate_original_kernel_address_space();
        page_table.free_all();
    }
}
pub fn map_user_page(page_table: &mut ArchPageTable<'_>, va: u64, pa: u64, writable: bool) {
    page_table.map_user_page(va, pa, writable);
}
pub fn user_physical_address(page_table: &ArchPageTable<'_>, va: u64) -> Option<u64> {
    page_table.physical_address(va)
}

const BOOTSTRAP_PAGE: u64 = 0x1000;
const SSTATUS_SUM: u64 = 1 << 18;
const USER_SSTATUS: u64 = SSTATUS_SUM | (3 << 13) | (1 << 5);
/// Install the first user-mode trampoline. It enters the normal syscall path
/// with ecall and then remains in user mode.
pub fn prepare_task_0_bootstrap(process: &mut crate::task::process::Process<'_>) {
    let code_page = crate::mm::frame_alloc::alloc_physical_page().expect("task: bootstrap page");
    process
        .page_table
        .map_user_page(BOOTSTRAP_PAGE, code_page, true);
    let stack_page = crate::mm::frame_alloc::alloc_physical_page().expect("task: bootstrap stack");
    process
        .page_table
        .map_user_page(USER_STACK_TOP - PAGE_SIZE as u64, stack_page, true);

    const EXEC_PATH: &[u8] = b"/sbin/doglinked";
    let code: [u32; 5] = [
        0x0000_0517,                              // auipc a0, 0
        0x0145_0513,                              // addi a0, a0, 20 (the path follows the code)
        ((EXEC_PATH.len() as u32) << 20) | 0x693, // addi a3, zero, path length
        0x0030_0893,                              // addi a7, zero, 3 (exec)
        0x0000_0073,                              // ecall
    ];
    let physical = process
        .page_table
        .physical_address(BOOTSTRAP_PAGE)
        .expect("task: bootstrap mapping missing");
    unsafe {
        core::ptr::write_bytes(crate::mm::phys_to_virt(physical) as *mut u8, 0, PAGE_SIZE);
        let destination = crate::mm::phys_to_virt(physical) as *mut u8;
        core::ptr::copy_nonoverlapping(
            code.as_ptr() as *const u8,
            destination,
            core::mem::size_of_val(&code),
        );
        core::ptr::copy_nonoverlapping(
            EXEC_PATH.as_ptr(),
            destination.add(core::mem::size_of_val(&code)),
            EXEC_PATH.len(),
        );
    }
    process.context = ProcessContext::default();
    initialize_exec_context(&mut process.context, BOOTSTRAP_PAGE, USER_STACK_TOP - 16);
}

pub const USER_STACK_TOP: u64 = 1 << 38;
const USER_STACK_BOTTOM: u64 = USER_STACK_TOP - 64 * 1024;

pub fn initialize_exec_context(context: &mut ProcessContext, entry: u64, stack: u64) {
    context.sepc = entry;
    context.sp = stack;
    context.sstatus = USER_SSTATUS;
    unsafe { core::arch::asm!("fence.i", options(nostack)) };
}
pub fn set_fork_return(parent: &mut ProcessContext, child: &mut ProcessContext, pid: usize) {
    parent.a0 = pid as u64;
    child.a0 = 0;
}
pub fn set_tls(_value: ArchTls) {}

const TRAP_STACK_PAGES: usize = 4;

pub fn allocate_trap_stack() -> u64 {
    let physical = crate::mm::frame_alloc::find_continuous_mem(TRAP_STACK_PAGES)
        .expect("task: unable to allocate supervisor trap stack");
    crate::mm::phys_to_virt(physical + (TRAP_STACK_PAGES * PAGE_SIZE) as u64)
}

/// Enter the first user context. The caller must have populated task 0's
/// context and activated its address space.
pub fn enter_task_0() -> ! {
    let context = crate::task::process::TASKS.lock()[0]
        .as_ref()
        .expect("task: task 0 is missing")
        .context;
    unsafe {
        let trap_stack = crate::task::process::TASKS.lock()[0]
            .as_ref()
            .expect("task: task 0 is missing")
            .trap_stack_top;
        core::arch::asm!(
            "csrw sscratch, {trap_stack}",
            "csrw sepc, {sepc}",
            "csrw sstatus, {sstatus}",
            "mv sp, {sp}",
            "sret",
            trap_stack = in(reg) trap_stack,
            sepc = in(reg) context.sepc,
            sstatus = in(reg) context.sstatus,
            sp = in(reg) context.sp,
            options(noreturn),
        );
    }
}

pub fn switch_context(context: &mut ProcessContext, next: usize, current_process_exited: bool) {
    use core::sync::atomic::Ordering;

    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    if !current_process_exited {
        tasks[current]
            .as_mut()
            .expect("task: current task disappeared")
            .context = *context;
    }
    let next_task = tasks[next].as_ref().expect("task: next task is missing");
    activate_address_space(&next_task.page_table);
    *context = next_task.context;
    crate::task::sched::CURRENT_TASK_ID.store(next, Ordering::Relaxed);
}

pub fn set_ring0_return(_context: &mut ProcessContext) {}

pub fn activate_address_space(page_table: &ArchPageTable<'_>) {
    // The task's supervisor stack and other HHDM data can have PTE_U set.
    unsafe {
        core::arch::asm!("csrs sstatus, {sum}", sum = in(reg) SSTATUS_SUM, options(nostack));
    }
    let satp = (*ORIGINAL_KERNEL_ADDRESS_SPACE & SATP_MODE_MASK)
        | ((page_table.root >> 12) & SATP_PPN_MASK);
    write_satp(satp);
    sfence_vma();
}

pub fn activate_original_kernel_address_space() {
    write_satp(*ORIGINAL_KERNEL_ADDRESS_SPACE);
    sfence_vma();
}

fn task_kernel_leaf(entry: u64) -> u64 {
    // The kernel ELF text is RX and must remain supervisor-executable. Limine
    // can also map writable HHDM data (including the framebuffer) as RWX.
    if entry & (PTE_EXECUTE | PTE_WRITE) == PTE_EXECUTE {
        entry & !PTE_USER
    } else {
        (entry & !PTE_EXECUTE) | PTE_USER
    }
}

fn clone_kernel_subtree(source: u64, level: u8) -> u64 {
    let destination = allocate_table();
    let source_entries = table(source);
    let destination_entries = table(destination);
    for index in 0..512 {
        let entry = unsafe { *source_entries.add(index) };
        if entry & PTE_VALID == 0 {
            continue;
        }
        let copied = if level > 0 && !is_leaf(entry) {
            pte_for_table(clone_kernel_subtree(pte_address(entry), level - 1))
        } else {
            task_kernel_leaf(entry)
        };
        unsafe { *destination_entries.add(index) = copied };
    }
    destination
}

fn copy_tree(source: u64, destination: u64, level: u8, user: bool) {
    let source_table = table(source);
    let destination_table = table(destination);
    for entry_index in 0..512 {
        let value = unsafe { *source_table.add(entry_index) };
        if value & PTE_VALID == 0 {
            continue;
        }
        let is_user = if level == levels_from_satp(*ORIGINAL_KERNEL_ADDRESS_SPACE) {
            entry_index < 256
        } else {
            user
        };
        if is_leaf(value) {
            let copied = if is_user {
                assert_eq!(level, 1, "task: expected a 4 KiB user mapping");
                let frame = crate::mm::frame_alloc::alloc_physical_page()
                    .expect("task: out of frames during fork");
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        table(pte_address(value)).cast::<u8>(),
                        table(frame).cast::<u8>(),
                        PAGE_SIZE,
                    );
                }
                crate::mm::frame_alloc::page_incref(frame);
                pte_for_leaf(frame, value & !(PTE_PPN_MASK << 10))
            } else {
                value
            };
            unsafe { *destination_table.add(entry_index) = copied };
            continue;
        }
        if !is_user {
            unsafe { *destination_table.add(entry_index) = value };
            continue;
        }
        let child = allocate_table();
        unsafe { *destination_table.add(entry_index) = pte_for_table(child) };
        copy_tree(pte_address(value), child, level - 1, true);
    }
}

fn free_tree(root: u64, level: u8, user_only: bool, user: bool) {
    let entries = table(root);
    for entry_index in 0..512 {
        let entry = unsafe { &mut *entries.add(entry_index) };
        let value = *entry;
        if value & PTE_VALID == 0 {
            continue;
        }
        let is_user = if level == levels_from_satp(*ORIGINAL_KERNEL_ADDRESS_SPACE) {
            entry_index < 256
        } else {
            user
        };
        if user_only && !is_user {
            continue;
        }
        *entry = 0;
        if is_leaf(value) {
            if is_user {
                let physical = pte_address(value);
                crate::mm::frame_alloc::page_decref(physical);
                if crate::mm::frame_alloc::page_getref(physical) == 0 {
                    crate::mm::frame_alloc::dealloc_physical_page(physical);
                }
            }
        } else if is_user {
            let child = pte_address(value);
            free_tree(child, level - 1, user_only, true);
            crate::mm::frame_alloc::dealloc_physical_page(child);
        }
    }
}

fn allocate_table() -> u64 {
    let physical =
        crate::mm::frame_alloc::alloc_physical_page().expect("task: out of page-table frames");
    unsafe { core::ptr::write_bytes(crate::mm::phys_to_virt(physical) as *mut u8, 0, PAGE_SIZE) };
    physical
}

fn table(physical: u64) -> *mut u64 {
    crate::mm::phys_to_virt(physical) as *mut u64
}

fn index(virtual_address: u64, level: u8) -> usize {
    ((virtual_address >> (12 + level as u64 * 9)) & 0x1ff) as usize
}

fn pte_address(entry: u64) -> u64 {
    ((entry >> 10) & PTE_PPN_MASK) << 12
}

fn pte_for_table(physical: u64) -> u64 {
    ((physical >> 12) << 10) | PTE_VALID
}

fn pte_for_leaf(physical: u64, flags: u64) -> u64 {
    ((physical >> 12) << 10) | flags
}

fn is_leaf(entry: u64) -> bool {
    entry & (PTE_READ | PTE_WRITE | PTE_EXECUTE) != 0
}

fn levels_from_satp(satp: u64) -> u8 {
    match satp >> 60 {
        8 => 3,
        9 => 4,
        10 => 5,
        mode => panic!("task: unsupported RISC-V satp mode {mode}"),
    }
}

fn satp_root(satp: u64) -> u64 {
    (satp & SATP_PPN_MASK) << 12
}

fn is_user_address(address: u64, levels: u8) -> bool {
    address < (1_u64 << (12 + (levels as u32 - 1) * 9))
}

fn read_satp() -> u64 {
    let satp: u64;
    unsafe { core::arch::asm!("csrr {satp}, satp", satp = out(reg) satp, options(nomem, nostack)) };
    satp
}

fn write_satp(satp: u64) {
    unsafe { core::arch::asm!("csrw satp, {satp}", satp = in(reg) satp, options(nostack)) };
}

fn sfence_vma() {
    unsafe { core::arch::asm!("sfence.vma", options(nostack)) };
}

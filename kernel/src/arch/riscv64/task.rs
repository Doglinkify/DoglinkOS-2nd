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
/// leaf frames are reference-counted for fork CoW.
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
        unsafe {
            core::ptr::copy_nonoverlapping(kernel_root.add(256), destination.add(256), 256);
        }
        Self {
            root,
            levels,
            _lifetime: PhantomData,
        }
    }

    /// Clone this task's mapping tree. User leaves remain physically shared,
    /// lose write permission in both mappings, and gain one frame reference.
    pub fn clone_for_fork(&mut self) -> Self {
        let root = allocate_table();
        copy_tree(self.root, root, self.levels, true, false);
        sfence_vma();
        Self {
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
}

pub fn activate_address_space(page_table: &ArchPageTable<'_>) {
    let satp = (*ORIGINAL_KERNEL_ADDRESS_SPACE & SATP_MODE_MASK)
        | ((page_table.root >> 12) & SATP_PPN_MASK);
    write_satp(satp);
    sfence_vma();
}

pub fn activate_original_kernel_address_space() {
    write_satp(*ORIGINAL_KERNEL_ADDRESS_SPACE);
    sfence_vma();
}

fn copy_tree(source: u64, destination: u64, level: u8, copying_process: bool, user: bool) {
    let source_table = table(source);
    let destination_table = table(destination);
    for entry_index in 0..512 {
        let source_entry = unsafe { &mut *source_table.add(entry_index) };
        let value = *source_entry;
        if value & PTE_VALID == 0 {
            continue;
        }
        let is_user = if level == levels_from_satp(*ORIGINAL_KERNEL_ADDRESS_SPACE) {
            entry_index < 256
        } else {
            user
        };
        if is_leaf(value) {
            let mut copied = value;
            if is_user {
                crate::mm::frame_alloc::page_incref(pte_address(value));
                if copying_process {
                    copied &= !PTE_WRITE;
                    *source_entry = copied;
                }
            }
            unsafe { *destination_table.add(entry_index) = copied };
            continue;
        }
        if !is_user {
            unsafe { *destination_table.add(entry_index) = value };
            continue;
        }
        let child = allocate_table();
        unsafe { *destination_table.add(entry_index) = pte_for_table(child) };
        copy_tree(pte_address(value), child, level - 1, copying_process, true);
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

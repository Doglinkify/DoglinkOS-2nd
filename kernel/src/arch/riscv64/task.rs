//! RISC-V task architecture glue.
//!
//! `ProcessContext` is the trap frame saved by `riscv64_trap_entry`.  Its
//! general-register portion deliberately retains the entry assembly's original
//! 256-byte slot layout.  `sepc` and `sstatus` follow it: all 31 writable GPRs
//! consume 248 bytes, so both CSRs cannot fit in the original save area.

use core::mem::{offset_of, size_of};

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

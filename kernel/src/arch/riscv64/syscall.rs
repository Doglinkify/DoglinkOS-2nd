//! RISC-V syscall trap glue.
//!
//! User programs issue `ecall` using the RISC-V ABI (`a7` for the syscall
//! number and `a0..a5` for arguments).  The common task dispatcher instead
//! consumes the project's pre-existing logical x86 register slots.  This file
//! translates between the two without exposing RISC-V CSRs to syscall code.

use super::task::ProcessContext;

/// Logical register frame consumed by the common syscall dispatcher.
///
/// Keep these fields aligned with the subset of x86 `ProcessContext` used by
/// `task::syscall`; it is intentionally an ABI adapter, not a universal trap
/// frame.
#[derive(Default)]
pub struct LogicalSyscallFrame {
    pub rax: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub rcx: u64,
}

impl From<&ProcessContext> for LogicalSyscallFrame {
    fn from(frame: &ProcessContext) -> Self {
        Self {
            rax: frame.a7,
            rdi: frame.a0,
            rsi: frame.a1,
            rdx: frame.a2,
            rcx: frame.a3,
            r8: frame.a4,
            r9: frame.a5,
            ..Self::default()
        }
    }
}

impl LogicalSyscallFrame {
    /// Write every logical slot that can carry a syscall return value back to
    /// the RISC-V argument/return registers.
    fn write_back(self, frame: &mut ProcessContext) {
        frame.a0 = self.rdi;
        frame.a1 = self.rsi;
        frame.a2 = self.rdx;
        frame.a3 = self.rcx;
        frame.a4 = self.r8;
        frame.a5 = self.r9;
        frame.a6 = self.r10;
        frame.a7 = self.rax;
    }
}

/// Dispatch an already-recognized U-mode `ecall`.
///
/// The supplied callback keeps this architecture glue independent from the
/// shared task module until that module is enabled for RISC-V (port step 8).
pub fn dispatch_user_ecall(
    frame: &mut ProcessContext,
    dispatch: impl FnOnce(&mut LogicalSyscallFrame),
) {
    frame.sepc = frame.sepc.wrapping_add(4);
    let mut logical = LogicalSyscallFrame::from(&*frame);
    dispatch(&mut logical);
    logical.write_back(frame);
}

/// RISC-V supervisor exception code for an `ecall` issued from U-mode.
pub const USER_ECALL_EXCEPTION: usize = 8;

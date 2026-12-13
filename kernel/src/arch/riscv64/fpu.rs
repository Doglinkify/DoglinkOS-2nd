/// Allow supervisor-mode floating-point instructions.
pub fn init() {
    const SSTATUS_FS_DIRTY: usize = 3 << 13;

    unsafe {
        core::arch::asm!(
            "csrs sstatus, {fs}",
            fs = in(reg) SSTATUS_FS_DIRTY,
            options(nostack),
        );
    }
}

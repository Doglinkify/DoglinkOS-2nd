use core::arch::{asm, global_asm};

use crate::arch::riscv64::task::ProcessContext;
use crate::println;

const SCAUSE_INTERRUPT_BIT: usize = 1usize << (usize::BITS - 1);
const SCAUSE_CODE_MASK: usize = !SCAUSE_INTERRUPT_BIT;
const SUPERVISOR_SOFTWARE_INTERRUPT: usize = 1;
const SUPERVISOR_TIMER_INTERRUPT: usize = 5;
const SUPERVISOR_EXTERNAL_INTERRUPT: usize = 9;

// The trap entry reserves a `ProcessContext` on the interrupted kernel stack.
// RISC-V traps do not switch stacks automatically, so it is currently suitable
// only for the kernel execution context established by Limine. Per-task trap
// stacks are introduced in port step 7.
global_asm!(
    r#"
    .align 2
    .global riscv64_trap_entry
riscv64_trap_entry:
    addi sp, sp, -272
    sd ra, 0(sp)
    sd t0, 32(sp)
    addi t0, sp, 272
    sd t0, 8(sp)
    sd gp, 16(sp)
    sd tp, 24(sp)
    sd t1, 40(sp)
    sd t2, 48(sp)
    sd s0, 56(sp)
    sd s1, 64(sp)
    sd a0, 72(sp)
    sd a1, 80(sp)
    sd a2, 88(sp)
    sd a3, 96(sp)
    sd a4, 104(sp)
    sd a5, 112(sp)
    sd a6, 120(sp)
    sd a7, 128(sp)
    sd s2, 136(sp)
    sd s3, 144(sp)
    sd s4, 152(sp)
    sd s5, 160(sp)
    sd s6, 168(sp)
    sd s7, 176(sp)
    sd s8, 184(sp)
    sd s9, 192(sp)
    sd s10, 200(sp)
    sd s11, 208(sp)
    sd t3, 216(sp)
    sd t4, 224(sp)
    sd t5, 232(sp)
    sd t6, 240(sp)
    csrr t0, sepc
    sd t0, 256(sp)
    csrr t0, sstatus
    sd t0, 264(sp)
    mv a0, sp
    call riscv64_trap_handler
    ld ra, 0(sp)
    ld gp, 16(sp)
    ld tp, 24(sp)
    ld t1, 40(sp)
    ld t2, 48(sp)
    ld s0, 56(sp)
    ld s1, 64(sp)
    ld a0, 72(sp)
    ld a1, 80(sp)
    ld a2, 88(sp)
    ld a3, 96(sp)
    ld a4, 104(sp)
    ld a5, 112(sp)
    ld a6, 120(sp)
    ld a7, 128(sp)
    ld s2, 136(sp)
    ld s3, 144(sp)
    ld s4, 152(sp)
    ld s5, 160(sp)
    ld s6, 168(sp)
    ld s7, 176(sp)
    ld s8, 184(sp)
    ld s9, 192(sp)
    ld s10, 200(sp)
    ld s11, 208(sp)
    ld t3, 216(sp)
    ld t4, 224(sp)
    ld t5, 232(sp)
    ld t6, 240(sp)
    ld t0, 256(sp)
    csrw sepc, t0
    ld t0, 264(sp)
    csrw sstatus, t0
    ld t0, 32(sp)
    ld sp, 8(sp)
    sret
"#,
);

unsafe extern "C" {
    fn riscv64_trap_entry();
}

/// Install the supervisor trap vector and enable the standard supervisor
/// interrupt classes. Global supervisor interrupts remain disabled until the
/// platform controllers and timer have been initialized.
pub fn init() {
    unsafe {
        asm!(
            "csrc sstatus, {interrupt_enable}",
            "csrw stvec, {entry}",
            "csrs sie, {sources}",
            entry = in(reg) riscv64_trap_entry as *const () as usize,
            sources = in(reg) (1usize << SUPERVISOR_SOFTWARE_INTERRUPT)
                | (1usize << SUPERVISOR_TIMER_INTERRUPT)
                | (1usize << SUPERVISOR_EXTERNAL_INTERRUPT),
            interrupt_enable = in(reg) 1usize << 1,
            options(nostack),
        );
    }
    println!("[INFO] interrupt: RISC-V supervisor trap vector installed");
}

/// Enable global supervisor interrupts after platform interrupt setup.
pub fn enable() {
    unsafe {
        asm!(
            "csrs sstatus, {interrupt_enable}",
            interrupt_enable = in(reg) 1usize << 1,
            options(nostack),
        );
    }
}

#[unsafe(no_mangle)]
extern "C" fn riscv64_trap_handler(frame: &mut ProcessContext) {
    let scause: usize;
    let stval: usize;
    unsafe {
        asm!(
            "csrr {scause}, scause",
            "csrr {stval}, stval",
            scause = out(reg) scause,
            stval = out(reg) stval,
            options(nostack, nomem),
        );
    }

    let code = scause & SCAUSE_CODE_MASK;
    if scause & SCAUSE_INTERRUPT_BIT != 0 {
        match code {
            SUPERVISOR_TIMER_INTERRUPT => {
                crate::arch::platform_interrupts::handle_timer_interrupt()
            }
            SUPERVISOR_EXTERNAL_INTERRUPT => {
                crate::arch::platform_interrupts::handle_external_interrupt()
            }
            _ => {
                println!("[WARN] interrupt: unhandled RISC-V supervisor interrupt {code}");
                unsafe {
                    asm!("csrc sie, {source}", source = in(reg) 1usize << code, options(nostack))
                };
            }
        }
        return;
    }

    if code == crate::arch::riscv64::syscall::USER_ECALL_EXCEPTION {
        crate::arch::riscv64::syscall::dispatch_user_ecall(frame, dispatch_user_syscall);
        return;
    }

    println!(
        "[ERROR] interrupt: RISC-V exception {code} at {:#x}, stval {stval:#x}",
        frame.sepc
    );
    crate::arch::halt();
}

fn dispatch_user_syscall(args: &mut crate::arch::riscv64::syscall::LogicalSyscallFrame) {
    // The shared task dispatcher is deliberately not compiled for RISC-V until
    // port step 8. Keeping the adapter callable now lets its ABI and trap-return
    // behavior be tested independently.
    println!(
        "[WARN] syscall: RISC-V syscall {} before task support",
        args.rax
    );
    args.rcx = u64::MAX;
}

use crate::task::process::ProcessContext;
use core::arch::naked_asm;
use x86_64::structures::idt::InterruptStackFrame;

/// `int 0x80` entry point for the existing x86 syscall ABI.
///
/// The push order is the `ProcessContext` layout. Keep it in sync with that
/// `#[repr(C)]` frame: syscall business logic consumes this logical layout,
/// while other architectures translate their trap frame before dispatching.
#[unsafe(naked)]
pub extern "x86-interrupt" fn syscall_handler(_: InterruptStackFrame) {
    naked_asm!(
        "push r15",
        "push r14",
        "push r13",
        "push r12",
        "push r11",
        "push r10",
        "push r9",
        "push r8",
        "push rdi",
        "push rbp",
        "push rsi",
        "push rdx",
        "push rcx",
        "push rbx",
        "push rax",
        "mov rdi, rsp",
        "call {}",
        "pop rax",
        "pop rbx",
        "pop rcx",
        "pop rdx",
        "pop rsi",
        "pop rbp",
        "pop rdi",
        "pop r8",
        "pop r9",
        "pop r10",
        "pop r11",
        "pop r12",
        "pop r13",
        "pop r14",
        "pop r15",
        "iretq",
        sym do_syscall,
    )
}

unsafe extern "C" fn do_syscall(args: *mut ProcessContext) {
    // The interrupt entry always passes the current kernel stack frame.
    crate::task::syscall::dispatch(unsafe { &mut *args });
}

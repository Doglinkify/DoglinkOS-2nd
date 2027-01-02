use crate::{arch::task::activate_original_kernel_address_space, task::process::ProcessContext};
use x86_64::structures::idt::InterruptStackFrame;

#[unsafe(naked)]
pub extern "x86-interrupt" fn syscall_handler(_: InterruptStackFrame) {
    core::arch::naked_asm!(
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
        sym do_syscall
    );
}

unsafe extern "C" fn do_syscall(context: *mut ProcessContext) {
    let c = unsafe { &mut *context };

    match c.rax as usize {
        0 => crate::task::syscall::sys_test(),
        1 => crate::task::syscall::sys_write(c.rdi as usize, c.rsi as *const u8, c.rcx as usize),
        2 => crate::task::syscall::sys_fork(c),
        3 => crate::task::syscall::sys_exec(c, c.rdi as *const u8, c.rcx as usize),
        4 => {
            activate_original_kernel_address_space();
            crate::task::syscall::sys_exit(c)
        }
        5 => c.rcx = crate::task::syscall::sys_read(),
        6 => crate::task::syscall::sys_setfsbase(c.rdi),
        7 => c.rsi = crate::task::syscall::sys_brk(c.rdi),
        8 => crate::task::syscall::sys_waitpid(c, c.rdi as usize),
        9 => c.rcx = crate::task::syscall::sys_getpid(),
        10 => c.rcx = crate::task::syscall::sys_getticks(),
        11 => {
            let current =
                crate::task::sched::CURRENT_TASK_ID.load(core::sync::atomic::Ordering::Relaxed);
            if c.rdi == 10 {
                // Legacy syscall: PID 0 may switch back to a ring-0 return frame.
                if current == 0 {
                    c.cs = x86_64::structures::gdt::SegmentSelector::new(
                        1,
                        x86_64::PrivilegeLevel::Ring0,
                    )
                    .0 as u64;
                    c.ss = x86_64::structures::gdt::SegmentSelector::new(
                        2,
                        x86_64::PrivilegeLevel::Ring0,
                    )
                    .0 as u64;
                    c.rcx = 0;
                } else {
                    c.rcx = u64::MAX;
                }
            } else {
                c.rcx = crate::task::syscall::sys_info(c.rdi);
            }
        }
        12 => {
            c.rsi = crate::task::syscall::sys_open(c.rdi as *const u8, c.rcx as usize, c.r10 != 0)
        }
        13 => crate::task::syscall::sys_read2(c.rsi as usize, c.rdi as *mut u8, c.rcx as usize),
        14 => c.r10 = crate::task::syscall::sys_seek(c.rsi as usize, c.rdi as usize, c.rcx),
        15 => crate::task::syscall::sys_close(c.rsi as usize),
        16 => crate::task::syscall::sys_remove(c.rdi as *const u8, c.rcx as usize),
        17 => crate::task::syscall::sys_mount(c),
        18 => c.rsi = crate::task::syscall::sys_opendir(c.rdi as *const u8, c.rcx as usize),
        19 => {
            c.r10 =
                crate::task::syscall::sys_getdents(c.rsi as usize, c.rdi as *mut _, c.rcx as usize)
        }
        20 => crate::task::syscall::sys_closedir(c.rsi as usize),
        21 => {
            let (result, extra) = crate::task::ipc::sys_ipc(c.rdi as usize, c.rsi, c.rdx, c.rcx);
            c.rax = result;
            c.rdx = extra;
        }
        22 => {
            c.r10 =
                crate::task::syscall::sys_read3(c.rsi as usize, c.rdi as *mut u8, c.rcx as usize)
        }
        _ => crate::println!("[WARN] task/syscall: syscall {} not present", c.rax),
    }
}

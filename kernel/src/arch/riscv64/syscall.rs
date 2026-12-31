use super::task::ProcessContext;
pub const USER_ECALL_EXCEPTION: usize = 8;

pub fn dispatch_supervisor_ecall(frame: &mut ProcessContext) {
    dispatch(frame, false);
    // The bootstrap ecall is made by the supervisor, but exec replaces the
    // frame with a user context. Return through sret into that context.
    frame.sstatus &= !(1 << 8);
    frame.sstatus |= 1 << 5;
}

pub fn dispatch_user_ecall(frame: &mut ProcessContext) {
    dispatch(frame, true);
}

fn dispatch(frame: &mut ProcessContext, advance_pc: bool) {
    if advance_pc {
        frame.sepc = frame.sepc.wrapping_add(4);
    }
    match frame.a7 as usize {
        0 => crate::task::syscall::sys_test(),
        1 => crate::task::syscall::sys_write(
            frame.a0 as usize,
            frame.a1 as *const u8,
            frame.a3 as usize,
        ),
        2 => crate::task::syscall::sys_fork(frame),
        3 => crate::task::syscall::sys_exec(frame, frame.a0 as *const u8, frame.a3 as usize),
        4 => crate::task::syscall::sys_exit(frame),
        5 => frame.a0 = crate::task::syscall::sys_read(),
        6 => crate::task::syscall::sys_setfsbase(frame.a0),
        7 => frame.a0 = crate::task::syscall::sys_brk(frame.a0),
        8 => crate::task::syscall::sys_waitpid(frame, frame.a0 as usize),
        9 => frame.a0 = crate::task::syscall::sys_getpid(),
        10 => frame.a0 = crate::task::syscall::sys_getticks(),
        11 => {
            frame.a0 = if frame.a0 == 10 {
                u64::MAX
            } else {
                crate::task::syscall::sys_info(frame.a0)
            }
        }
        12 => {
            frame.a0 = crate::task::syscall::sys_open(
                frame.a0 as *const u8,
                frame.a3 as usize,
                frame.a4 != 0,
            )
        }
        13 => crate::task::syscall::sys_read2(
            frame.a1 as usize,
            frame.a0 as *mut u8,
            frame.a3 as usize,
        ),
        14 => {
            frame.a0 =
                crate::task::syscall::sys_seek(frame.a1 as usize, frame.a3 as usize, frame.a0)
        }
        15 => crate::task::syscall::sys_close(frame.a0 as usize),
        16 => crate::task::syscall::sys_remove(frame.a0 as *const u8, frame.a3 as usize),
        18 => {
            frame.a0 = crate::task::syscall::sys_opendir(frame.a0 as *const u8, frame.a3 as usize)
        }
        19 => {
            frame.a0 = crate::task::syscall::sys_getdents(
                frame.a1 as usize,
                frame.a0 as *mut _,
                frame.a3 as usize,
            )
        }
        20 => crate::task::syscall::sys_closedir(frame.a0 as usize),
        21 => {
            let (result, extra) =
                crate::task::ipc::sys_ipc(frame.a0 as usize, frame.a1, frame.a2, frame.a3);
            frame.a0 = result;
            frame.a1 = extra;
        }
        22 => {
            frame.a0 = crate::task::syscall::sys_read3(
                frame.a1 as usize,
                frame.a0 as *mut u8,
                frame.a3 as usize,
            )
        }
        _ => crate::println!(
            "[WARN] task/syscall: RISC-V syscall {} not present",
            frame.a7
        ),
    }
}

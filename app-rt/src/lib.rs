#![no_std]

#[cfg(target_arch = "x86_64")]
pub fn sys_test() {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 0
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_write(fd: usize, buf: &str) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 1,
            in("rdi") fd,
            in("rsi") buf.as_ptr(),
            in("rcx") buf.len(),
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_fork() -> usize {
    let fork_result: usize;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 2,
            out("rcx") fork_result,
        );
    }
    fork_result
}

#[cfg(target_arch = "x86_64")]
pub fn sys_exec(path: &str) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 3,
            in("rdi") path.as_ptr(),
            in("rcx") path.len(),
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_exit() -> ! {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 4,
        );
        unreachable!();
    }
}

#[cfg(target_arch = "x86_64")]
fn raw_sys_read() -> u8 {
    let result: u64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 5,
            out("rcx") result,
        );
    }
    result as u8
}

#[cfg(target_arch = "x86_64")]
pub fn sys_read() -> u8 {
    let mut ch = raw_sys_read();
    while ch == 0xff {
        ch = raw_sys_read();
    }
    ch
}

#[cfg(target_arch = "x86_64")]
pub fn sys_waitpid(pid: usize) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 8,
            in("rdi") pid,
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_getpid() -> usize {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 9,
            out("rcx") res,
        );
        res
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_getticks() -> usize {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 10,
            out("rcx") res,
        );
        res
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_info(tp: u64) -> Option<usize> {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 11,
            in("rdi") tp,
            out("rcx") res,
        );
        match res {
            usize::MAX => None,
            v => Some(v),
        }
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_open(name: &str, do_create: bool) -> Option<usize> {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 12,
            in("rdi") name.as_ptr(),
            in("rcx") name.len(),
            in("r10") do_create as usize,
            out("rsi") res,
        );
        match res {
            usize::MAX => None,
            v => Some(v),
        }
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_read2(fd: usize, buf: &mut [u8]) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 13,
            in("rsi") fd,
            in("rdi") buf.as_mut_ptr(),
            in("rcx") buf.len(),
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_read3(fd: usize, buf: &mut [u8]) -> usize {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 22,
            in("rsi") fd,
            in("rdi") buf.as_mut_ptr(),
            in("rcx") buf.len(),
            out("r10") res,
        );
        res
    }
}

pub const SEEK_CUR: usize = 0;
pub const SEEK_END: usize = 1;
pub const SEEK_SET: usize = 2;

#[cfg(target_arch = "x86_64")]
pub fn sys_seek(fd: usize, offset: isize, from: usize) -> usize {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 14,
            in("rsi") fd,
            in("rdi") from,
            in("rcx") offset,
            out("r10") res,
        );
        res
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_close(fd: usize) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 15,
            in("rsi") fd,
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_remove(name: &str) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 16,
            in("rdi") name.as_ptr(),
            in("rcx") name.len(),
        );
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_mount(typ: usize, disk: usize, part: usize, mountpoint: &str) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 17,
            in("rdi") mountpoint.as_ptr(),
            in("rcx") mountpoint.len(),
            in("rsi") typ,
            in("rdx") disk,
            in("r9") part,
        );
    }
}

pub const DIRENT_NAME_CAP: usize = 255;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct DirEntry {
    pub is_dir: u8,
    pub name: [u8; DIRENT_NAME_CAP],
}

impl DirEntry {
    pub const fn empty() -> Self {
        Self {
            is_dir: 0,
            name: [0; DIRENT_NAME_CAP],
        }
    }

    pub fn name(&self) -> &str {
        let len = self
            .name
            .iter()
            .position(|&x| x == 0)
            .unwrap_or(DIRENT_NAME_CAP);
        core::str::from_utf8(&self.name[..len]).unwrap_or("")
    }

    pub fn is_dir(&self) -> bool {
        self.is_dir != 0
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_opendir(path: &str) -> Option<usize> {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 18,
            in("rdi") path.as_ptr(),
            in("rcx") path.len(),
            out("rsi") res,
        );
        match res {
            usize::MAX => None,
            v => Some(v),
        }
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_getdents(fd: usize, entries: &mut [DirEntry]) -> Option<usize> {
    unsafe {
        let res;
        core::arch::asm!(
            "int 0x80",
            in("rax") 19,
            in("rsi") fd,
            in("rdi") entries.as_mut_ptr(),
            in("rcx") entries.len(),
            out("r10") res,
        );
        match res {
            usize::MAX => None,
            v => Some(v),
        }
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_closedir(fd: usize) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 20,
            in("rsi") fd,
        );
    }
}

pub const IPC_CMD_CREATE: usize = 0;
pub const IPC_CMD_SEND: usize = 1;
pub const IPC_CMD_RECV: usize = 2;
pub const IPC_CMD_CLOSE: usize = 3;
pub const IPC_CMD_DUP: usize = 4;
pub const IPC_CMD_BIND: usize = 5;
pub const IPC_CMD_CONNECT: usize = 6;
pub const IPC_CMD_ACCEPT: usize = 7;

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc(
    cmd: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
    arg3: usize,
    arg4: usize,
) -> isize {
    let ret: isize;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 21,
            in("rdi") cmd,
            in("rsi") arg0,
            in("rdx") arg1,
            in("rcx") arg2,
            in("r8") arg3,
            in("r9") arg4,
            lateout("rax") ret,
        );
    }
    ret
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_create() -> Option<(usize, usize)> {
    let left: isize;
    let right: usize;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") 21,
            in("rdi") IPC_CMD_CREATE,
            lateout("rax") left,
            lateout("rdx") right,
        );
    }
    if left < 0 {
        None
    } else {
        Some((left as usize, right))
    }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_send(handle: usize, buf: &[u8]) -> isize {
    sys_ipc(IPC_CMD_SEND, handle, buf.as_ptr() as usize, buf.len(), 0, 0)
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_recv(handle: usize, buf: &mut [u8]) -> isize {
    sys_ipc(
        IPC_CMD_RECV,
        handle,
        buf.as_mut_ptr() as usize,
        buf.len(),
        0,
        0,
    )
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_close(handle: usize) -> isize {
    sys_ipc(IPC_CMD_CLOSE, handle, 0, 0, 0, 0)
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_dup(handle: usize) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_DUP, handle, 0, 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_bind(name: &str) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_BIND, name.as_ptr() as usize, name.len(), 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_connect(name: &str) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_CONNECT, name.as_ptr() as usize, name.len(), 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "x86_64")]
pub fn sys_ipc_accept(handle: usize) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_ACCEPT, handle, 0, 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn riscv_syscall0(number: usize) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!("ecall", in("a7") number, lateout("a0") result);
    }
    result
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn riscv_syscall1(number: usize, arg0: usize) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!("ecall", in("a7") number, inlateout("a0") arg0 => result);
    }
    result
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn riscv_syscall3(number: usize, arg0: usize, arg1: usize, arg2: usize) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!("ecall", in("a7") number, inlateout("a0") arg0 => result, in("a1") arg1, in("a3") arg2);
    }
    result
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn riscv_syscall_open(path: &str, create: bool) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 12usize,
            inlateout("a0") path.as_ptr() as usize => result,
            in("a3") path.len(),
            in("a4") create as usize,
        );
    }
    result
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn riscv_syscall5(
    number: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
    arg3: usize,
    arg4: usize,
) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") number,
            inlateout("a0") arg0 => result,
            in("a1") arg1,
            in("a2") arg2,
            in("a3") arg3,
            in("a4") arg4,
        );
    }
    result
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn riscv_syscall6(
    number: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
    arg3: usize,
    arg4: usize,
    arg5: usize,
) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!("ecall", in("a7") number, inlateout("a0") arg0 => result, inlateout("a1") arg1 => _, in("a2") arg2, in("a3") arg3, in("a4") arg4, in("a5") arg5);
    }
    result
}

#[cfg(target_arch = "riscv64")]
pub fn sys_test() {
    riscv_syscall0(0);
}

#[cfg(target_arch = "riscv64")]
pub fn sys_write(fd: usize, buf: &str) {
    riscv_syscall3(1, fd, buf.as_ptr() as usize, buf.len());
}

#[cfg(target_arch = "riscv64")]
pub fn sys_fork() -> usize {
    riscv_syscall0(2)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_brk(value: usize) -> usize {
    riscv_syscall1(7, value)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_exec(path: &str) {
    riscv_syscall3(3, path.as_ptr() as usize, 0, path.len());
}

#[cfg(target_arch = "riscv64")]
pub fn sys_exit() -> ! {
    riscv_syscall0(4);
    unreachable!()
}

#[cfg(target_arch = "riscv64")]
fn raw_sys_read() -> u8 {
    riscv_syscall0(5) as u8
}

#[cfg(target_arch = "riscv64")]
pub fn sys_read() -> u8 {
    let mut ch = raw_sys_read();
    while ch == 0xff {
        ch = raw_sys_read();
    }
    ch
}

#[cfg(target_arch = "riscv64")]
pub fn sys_waitpid(pid: usize) {
    riscv_syscall1(8, pid);
}

#[cfg(target_arch = "riscv64")]
pub fn sys_getpid() -> usize {
    riscv_syscall0(9)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_getticks() -> usize {
    riscv_syscall0(10)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_info(tp: u64) -> Option<usize> {
    match riscv_syscall1(11, tp as usize) {
        usize::MAX => None,
        value => Some(value),
    }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_open(name: &str, do_create: bool) -> Option<usize> {
    match riscv_syscall_open(name, do_create) {
        usize::MAX => None,
        value => Some(value),
    }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_read2(fd: usize, buf: &mut [u8]) {
    riscv_syscall3(13, buf.as_mut_ptr() as usize, fd, buf.len());
}

#[cfg(target_arch = "riscv64")]
pub fn sys_read3(fd: usize, buf: &mut [u8]) -> usize {
    riscv_syscall3(22, buf.as_mut_ptr() as usize, fd, buf.len())
}

#[cfg(target_arch = "riscv64")]
pub fn sys_seek(fd: usize, offset: isize, from: usize) -> usize {
    riscv_syscall3(14, offset as usize, fd, from)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_close(fd: usize) {
    riscv_syscall1(15, fd);
}

#[cfg(target_arch = "riscv64")]
pub fn sys_remove(name: &str) {
    riscv_syscall3(16, name.as_ptr() as usize, 0, name.len());
}

#[cfg(target_arch = "riscv64")]
pub fn sys_mount(typ: usize, disk: usize, part: usize, mountpoint: &str) {
    riscv_syscall5(
        17,
        mountpoint.as_ptr() as usize,
        typ,
        disk,
        mountpoint.len(),
        part,
    );
}

#[cfg(target_arch = "riscv64")]
pub fn sys_opendir(path: &str) -> Option<usize> {
    match riscv_syscall3(18, path.as_ptr() as usize, 0, path.len()) {
        usize::MAX => None,
        value => Some(value),
    }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_getdents(fd: usize, entries: &mut [DirEntry]) -> Option<usize> {
    match riscv_syscall3(19, entries.as_mut_ptr() as usize, fd, entries.len()) {
        usize::MAX => None,
        value => Some(value),
    }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_closedir(fd: usize) {
    riscv_syscall1(20, fd);
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc(
    cmd: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
    arg3: usize,
    arg4: usize,
) -> isize {
    riscv_syscall6(21, cmd, arg0, arg1, arg2, arg3, arg4) as isize
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_create() -> Option<(usize, usize)> {
    let left: isize;
    let right: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 21usize,
            inlateout("a0") IPC_CMD_CREATE => left,
            lateout("a1") right,
        );
    }
    if left < 0 {
        None
    } else {
        Some((left as usize, right))
    }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_send(handle: usize, buf: &[u8]) -> isize {
    sys_ipc(IPC_CMD_SEND, handle, buf.as_ptr() as usize, buf.len(), 0, 0)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_recv(handle: usize, buf: &mut [u8]) -> isize {
    sys_ipc(
        IPC_CMD_RECV,
        handle,
        buf.as_mut_ptr() as usize,
        buf.len(),
        0,
        0,
    )
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_close(handle: usize) -> isize {
    sys_ipc(IPC_CMD_CLOSE, handle, 0, 0, 0, 0)
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_dup(handle: usize) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_DUP, handle, 0, 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_bind(name: &str) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_BIND, name.as_ptr() as usize, name.len(), 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_connect(name: &str) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_CONNECT, name.as_ptr() as usize, name.len(), 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[cfg(target_arch = "riscv64")]
pub fn sys_ipc_accept(handle: usize) -> Option<usize> {
    let res = sys_ipc(IPC_CMD_ACCEPT, handle, 0, 0, 0, 0);
    if res < 0 { None } else { Some(res as usize) }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => ($crate::_print(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($arg:tt)*) => ($crate::print!("{}\n", format_args!($($arg)*)));
}

struct Stdout;

impl core::fmt::Write for Stdout {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        sys_write(1, s);
        Ok(())
    }
}

pub fn _print(args: core::fmt::Arguments) {
    use core::fmt::Write;
    let _ = Stdout.write_fmt(args);
}

#[macro_export]
macro_rules! eprint {
    ($($arg:tt)*) => ($crate::_eprint(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! eprintln {
    () => ($crate::eprint!("\n"));
    ($($arg:tt)*) => ($crate::eprint!("{}\n", format_args!($($arg)*)));
}

struct Stderr;

impl core::fmt::Write for Stderr {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        sys_write(0, s);
        Ok(())
    }
}

pub fn _eprint(args: core::fmt::Arguments) {
    use core::fmt::Write;
    let _ = Stderr.write_fmt(args);
}

#[panic_handler]
fn rust_panic(info: &core::panic::PanicInfo) -> ! {
    eprint!("error: program panicked");
    if let Some(location) = info.location() {
        eprint!(" at file {} line {}", location.file(), location.line());
    }
    eprintln!(": {}", info.message());
    sys_exit();
}

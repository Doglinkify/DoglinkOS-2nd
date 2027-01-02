use crate::println;
use crate::vfs::SeekFrom;
use core::sync::atomic::Ordering;

pub fn sys_test() {
    println!("test syscall");
}
pub fn sys_write(fd: usize, ptr: *const u8, len: usize) {
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    if let Some(file) = tasks[current].as_mut().unwrap().files[fd].as_ref() {
        file.lock()
            .write_all(unsafe { core::slice::from_raw_parts(ptr, len) });
    }
}
pub fn sys_fork(context: &mut crate::arch::task::ProcessContext) {
    crate::task::process::do_fork(context);
}
pub fn sys_exec(context: &mut crate::arch::task::ProcessContext, ptr: *const u8, len: usize) {
    crate::task::process::do_exec(context, ptr, len);
}
pub fn sys_exit(context: &mut crate::arch::task::ProcessContext) {
    crate::task::process::do_exit(context);
}
pub fn sys_read() -> u64 {
    // A PS/2 byte can arrive between the IRQ acknowledgement and the next
    // polling interval. Poll once while a task is blocked in the legacy
    // non-blocking stdin ABI so QMP-injected keyboard input cannot be lost.
    #[cfg(target_arch = "x86_64")]
    crate::arch::inputdev::poll_once();
    crate::stdio::read_stdin().unwrap_or(0xff) as u64
}
#[cfg(target_arch = "x86_64")]
pub fn sys_setfsbase(value: u64) {
    crate::arch::task::set_tls(value);
}

#[cfg(target_arch = "riscv64")]
pub fn sys_setfsbase(_value: u64) {
    // Syscall 6 is reserved on RISC-V; it is intentionally not a TLS mechanism.
}
pub fn sys_brk(value: u64) -> u64 {
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    let task = tasks[current].as_mut().unwrap();
    let old = task.brk;
    #[cfg(target_arch = "riscv64")]
    if value != 0 {
        if !task.page_table.grow_heap(old, value) {
            return u64::MAX;
        }
        task.brk = value;
    }
    #[cfg(target_arch = "x86_64")]
    if value != 0 {
        task.brk = value;
    }
    old
}
pub fn sys_waitpid(context: &mut crate::arch::task::ProcessContext, pid: usize) {
    crate::task::sched::block_current(context, crate::task::process::WaitReason::WaitPid(pid));
}
pub fn sys_getpid() -> u64 {
    crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed) as u64
}
pub fn sys_getticks() -> u64 {
    crate::task::sched::TOTAL_TICKS.load(Ordering::Relaxed) as u64
}
pub fn sys_info(query: u64) -> u64 {
    match query {
        0 => crate::console::TERMINAL.lock().columns() as u64,
        1 => crate::console::TERMINAL.lock().rows() as u64,
        2 => sys_getpid(),
        3 => sys_getticks(),
        4 => {
            crate::console::ECHO_FLAG.store(false, Ordering::Relaxed);
            0
        }
        5 => {
            crate::console::ECHO_FLAG.store(true, Ordering::Relaxed);
            0
        }
        6 => crate::console::FRAMEBUFFER.width as u64,
        7 => crate::console::FRAMEBUFFER.height as u64,
        8 => crate::console::FRAMEBUFFER.addr as u64,
        9 => crate::console::FRAMEBUFFER.pitch as u64,
        _ => u64::MAX,
    }
}
pub fn sys_open(ptr: *const u8, len: usize, create: bool) -> u64 {
    let path = unsafe { core::str::from_utf8(core::slice::from_raw_parts(ptr, len)).unwrap() };
    let file = if create {
        crate::vfs::create_file_or_open_existing(path).ok()
    } else {
        crate::vfs::get_file(path).ok()
    };
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    let task = tasks[current].as_mut().unwrap();
    if let Some(file) = file {
        if let Some((slot, _)) = task.files.iter().enumerate().find(|(_, x)| x.is_none()) {
            task.files[slot] = Some(file);
            return slot as u64;
        }
    }
    u64::MAX
}
pub fn sys_read2(fd: usize, ptr: *mut u8, len: usize) {
    let buf = unsafe { core::slice::from_raw_parts_mut(ptr, len) };
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let tasks = crate::task::process::TASKS.lock();
    tasks[current].as_ref().unwrap().files[fd]
        .as_ref()
        .unwrap()
        .lock()
        .read_exact(buf);
}
pub fn sys_read3(fd: usize, ptr: *mut u8, len: usize) -> u64 {
    let buf = unsafe { core::slice::from_raw_parts_mut(ptr, len) };
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let tasks = crate::task::process::TASKS.lock();
    tasks[current].as_ref().unwrap().files[fd]
        .as_ref()
        .unwrap()
        .lock()
        .read(buf) as u64
}
pub fn sys_seek(fd: usize, whence: usize, offset: u64) -> u64 {
    let pos = match whence {
        0 => SeekFrom::Current(offset as isize),
        1 => SeekFrom::End(offset as isize),
        2 => SeekFrom::Start(offset as usize),
        _ => return u64::MAX,
    };
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let tasks = crate::task::process::TASKS.lock();
    tasks[current].as_ref().unwrap().files[fd]
        .as_ref()
        .unwrap()
        .lock()
        .seek(pos) as u64
}
pub fn sys_close(fd: usize) {
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    crate::task::process::TASKS.lock()[current]
        .as_mut()
        .unwrap()
        .files[fd] = None;
}
pub fn sys_remove(ptr: *const u8, len: usize) {
    crate::vfs::remove_file(unsafe {
        core::str::from_utf8(core::slice::from_raw_parts(ptr, len)).unwrap()
    });
}

#[cfg(target_arch = "x86_64")]
pub fn sys_mount(context: &mut crate::arch::task::ProcessContext) {
    use crate::blockdev::partition::ahci::AhciPartition;
    use crate::blockdev::partition::nvme::NvmePartition;
    use crate::blockdev::partition::usb::UsbPartition;

    let mountpoint = unsafe {
        core::str::from_utf8(core::slice::from_raw_parts(
            context.rdi as *const u8,
            context.rcx as usize,
        ))
        .unwrap()
    };
    let mounted = match context.rsi as usize {
        0 => crate::blockdev::ahci::AHCI
            .iter()
            .nth(context.rdx as usize)
            .and_then(|device| AhciPartition::new(device, context.r9 as usize).ok())
            .and_then(|partition| {
                crate::vfs::mount(Some(partition), mountpoint, crate::vfs::get_fat_fs).ok()
            })
            .is_some(),
        1 => crate::blockdev::nvme::NVME
            .iter()
            .nth(context.rdx as usize)
            .and_then(|device| device.into_iter().next())
            .and_then(|device| NvmePartition::new(device, context.r9 as usize).ok())
            .and_then(|partition| {
                crate::vfs::mount(Some(partition), mountpoint, crate::vfs::get_fat_fs).ok()
            })
            .is_some(),
        2 => crate::blockdev::usb::UsbBlockDevice::open(context.rdx as usize)
            .and_then(|device| UsbPartition::new(device, context.r9 as usize).ok())
            .and_then(|partition| {
                crate::vfs::mount(Some(partition), mountpoint, crate::vfs::get_fat_fs).ok()
            })
            .is_some(),
        _ => false,
    };
    context.r10 = if mounted { 0 } else { u64::MAX };
}

pub fn sys_opendir(ptr: *const u8, len: usize) -> u64 {
    let path = unsafe { core::str::from_utf8(core::slice::from_raw_parts(ptr, len)).unwrap() };
    let Some(dir) = crate::vfs::get_directory(path).ok() else {
        return u64::MAX;
    };
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = crate::task::process::TASKS.lock();
    let task = tasks[current].as_mut().unwrap();
    if let Some((slot, _)) = task
        .directories
        .iter()
        .enumerate()
        .find(|(_, x)| x.is_none())
    {
        task.directories[slot] = Some(dir);
        slot as u64
    } else {
        u64::MAX
    }
}
pub fn sys_getdents(fd: usize, ptr: *mut crate::vfs::DirEntry, len: usize) -> u64 {
    let buf = unsafe { core::slice::from_raw_parts_mut(ptr, len) };
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let tasks = crate::task::process::TASKS.lock();
    tasks[current].as_ref().unwrap().directories[fd]
        .as_ref()
        .map(|x| x.lock().getdents(buf) as u64)
        .unwrap_or(u64::MAX)
}
pub fn sys_closedir(fd: usize) {
    let current = crate::task::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    crate::task::process::TASKS.lock()[current]
        .as_mut()
        .unwrap()
        .directories[fd] = None;
}

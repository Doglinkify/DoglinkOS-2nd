use crate::arch::task::{ArchFpuState, ArchPageTable};
use crate::task::ipc::{self, IpcHandle};
use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cmp::max;
use core::sync::atomic::{AtomicUsize, Ordering};
use spin::Mutex;

pub use crate::arch::task::ProcessContext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitReason {
    WaitPid(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Runnable,
    Blocked(WaitReason),
}

pub struct Process<'a> {
    pub page_table: ArchPageTable<'a>,
    pub context: ProcessContext,
    pub trap_stack_top: u64,
    pub fpu_state: ArchFpuState,
    pub tm: u64,
    pub fs: u64,
    pub brk: u64,
    pub exe_path: Option<String>,
    pub state: ProcessState,
    pub files: [Option<Arc<Mutex<dyn crate::vfs::VfsFile>>>; 64],
    pub directories: [Option<Arc<Mutex<dyn crate::vfs::VfsDirHandle>>>; 64],
    pub ipc_handles: [Option<IpcHandle>; ipc::IPC_MAX_HANDLES],
}

const FPU_INIT: ArchFpuState = [0; 32];

impl Process<'_> {
    pub fn task_0() -> Self {
        let mut files = [const { None }; 64];
        files[0] = crate::vfs::get_file("/dev/stderr").ok();
        files[1] = crate::vfs::get_file("/dev/stdout").ok();

        Self {
            page_table: crate::arch::task::new_task_0_page_table(),
            context: ProcessContext::default(),
            trap_stack_top: crate::arch::task::allocate_trap_stack(),
            fpu_state: FPU_INIT,
            tm: 10,
            fs: 0,
            brk: 0,
            exe_path: None,
            state: ProcessState::Runnable,
            files,
            directories: [const { None }; 64],
            ipc_handles: [const { None }; ipc::IPC_MAX_HANDLES],
        }
    }

    pub fn copy_process(&mut self, context: &mut ProcessContext, new_tid: usize) -> Self {
        let mut child_context = *context;
        crate::arch::task::set_fork_return(context, &mut child_context, new_tid);
        Self {
            page_table: crate::arch::task::clone_page_table(&mut self.page_table),
            context: child_context,
            trap_stack_top: crate::arch::task::allocate_trap_stack(),
            fpu_state: FPU_INIT,
            tm: 0,
            fs: self.fs,
            brk: self.brk,
            exe_path: self.exe_path.clone(),
            state: ProcessState::Runnable,
            files: self.files.clone(),
            directories: self.directories.clone(),
            ipc_handles: ipc::clone_handle_table(&self.ipc_handles),
        }
    }

    pub fn free_page_tables(&mut self, user_only: bool) {
        crate::arch::task::free_page_table(&mut self.page_table, user_only);
    }
}

pub static TASKS: Mutex<Vec<Option<Process>>> = Mutex::new(Vec::new());

pub fn do_fork(context: &mut ProcessContext) {
    static NEXT_TID: AtomicUsize = AtomicUsize::new(1);
    let new_tid = NEXT_TID.fetch_add(1, Ordering::Relaxed) + 1;
    let mut tasks = TASKS.lock();
    let new_process = tasks[super::sched::CURRENT_TASK_ID.load(Ordering::Relaxed)]
        .as_mut()
        .unwrap()
        .copy_process(context, new_tid);
    if tasks.len() <= new_tid {
        tasks.resize_with(new_tid + 1, || None);
    }
    tasks[new_tid] = Some(new_process);
}

fn load_executable(task: &mut Process<'_>, context: &mut ProcessContext, path: String) -> bool {
    let Ok(file) = crate::vfs::get_file(&path) else {
        return false;
    };
    let mut file = file.lock();
    let size = file.size();
    let mut buf = alloc::vec![0u8; size];
    file.read_exact(&mut buf);
    let Ok(elf) = goblin::elf::Elf::parse(&buf) else {
        return false;
    };

    task.free_page_tables(true);
    task.context = ProcessContext::default();
    task.fpu_state = FPU_INIT;
    task.fs = 0;
    task.brk = 0;
    task.exe_path = Some(path);
    task.state = ProcessState::Runnable;
    for ph in elf.program_headers {
        if ph.p_type != goblin::elf::program_header::PT_LOAD {
            continue;
        }
        let start = ph.p_vaddr & !4095;
        let end = (ph.p_vaddr + ph.p_memsz + 4095) & !4095;
        task.brk = max(task.brk, ph.p_vaddr + ph.p_memsz);
        let mut va = start;
        while va < end {
            let pa = crate::mm::frame_alloc::alloc_physical_page().unwrap();
            crate::arch::task::map_user_page(&mut task.page_table, va, pa, true);
            unsafe {
                core::ptr::write_bytes(
                    crate::mm::phys_to_virt(pa) as *mut u8,
                    0,
                    crate::mm::frame_alloc::PAGE_SIZE,
                );
            }
            va += crate::mm::frame_alloc::PAGE_SIZE as u64;
        }
        let segment = &buf[ph.file_range()];
        for (offset, byte) in segment.iter().enumerate() {
            let va = ph.p_vaddr + offset as u64;
            let pa = crate::arch::task::user_physical_address(&task.page_table, va)
                .expect("task: ELF segment copy reached an unmapped page");
            unsafe { core::ptr::write_volatile(crate::mm::phys_to_virt(pa) as *mut u8, *byte) };
        }
    }

    #[cfg(target_arch = "riscv64")]
    task.page_table.map_exec_stack();
    #[cfg(target_arch = "x86_64")]
    {
        let stack_page = crate::mm::frame_alloc::alloc_physical_page().unwrap();
        let stack_va = crate::arch::task::USER_STACK_TOP - crate::mm::frame_alloc::PAGE_SIZE as u64;
        crate::arch::task::map_user_page(&mut task.page_table, stack_va, stack_page, true);
    }
    crate::arch::task::initialize_exec_context(
        context,
        elf.entry,
        crate::arch::task::USER_STACK_TOP - 16,
    );
    task.context = *context;
    true
}

/// Create the first user process without entering the user syscall ABI.
pub fn create_init_task() {
    let mut tasks = TASKS.lock();
    let mut process = Process::task_0();
    let mut context = ProcessContext::default();
    if !load_executable(&mut process, &mut context, "/sbin/doglinked".to_owned()) {
        panic!("task: unable to load /sbin/doglinked for PID 1");
    }
    process.context = context;

    if tasks.len() <= 1 {
        tasks.resize_with(2, || None);
    }
    tasks[1] = Some(process);
}

pub fn do_exec(context: &mut ProcessContext, path_ptr: *const u8, path_len: usize) {
    let Ok(path) =
        (unsafe { core::str::from_utf8(core::slice::from_raw_parts(path_ptr, path_len)) })
    else {
        return;
    };
    let current = super::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    let mut tasks = TASKS.lock();
    let task = tasks[current].as_mut().unwrap();
    if !load_executable(task, context, path.to_owned()) {
        return;
    }
    task.context = *context;
}

pub fn do_exit(context: &mut ProcessContext) {
    let current = super::sched::CURRENT_TASK_ID.load(Ordering::Relaxed);
    if current == super::sched::IDLE_TASK_ID {
        return;
    }
    {
        let mut tasks = TASKS.lock();
        if let Some(task) = tasks[current].as_mut() {
            ipc::release_handle_table(&mut task.ipc_handles);
            task.free_page_tables(false);
        }
        tasks[current] = None;
    }

    super::sched::schedule(context, true);
}

pub mod ipc;
pub mod process;
pub mod sched;
pub mod syscall;

pub fn init() -> ! {
    {
        let mut tasks = self::process::TASKS.lock();
        if tasks.is_empty() {
            tasks.push(Some(self::process::Process::task_0()));
        } else {
            tasks[0] = Some(self::process::Process::task_0());
        }
        crate::arch::task::prepare_task_0_bootstrap(&mut tasks[0].as_mut().unwrap());
        crate::arch::task::activate_address_space(&tasks[0].as_ref().unwrap().page_table);
    }
    self::process::create_init_task();
    self::sched::SCHEDULER_READY.store(true, core::sync::atomic::Ordering::Release);
    crate::arch::task::enter_task_0()
}

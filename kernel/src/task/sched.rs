use core::sync::atomic::{AtomicUsize, Ordering};

use super::process::ProcessContext;
use super::process::ProcessState;
use super::process::WaitReason;

pub static CURRENT_TASK_ID: AtomicUsize = AtomicUsize::new(0);
pub static TOTAL_TICKS: AtomicUsize = AtomicUsize::new(0);
pub static SCHEDULER_READY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
pub(crate) const IDLE_TASK_ID: usize = 0;

pub fn block_current(context: &mut ProcessContext, reason: WaitReason) {
    let current = CURRENT_TASK_ID.load(Ordering::Relaxed);
    {
        let mut tasks = super::process::TASKS.lock();
        if let Some(task) = tasks[current].as_mut() {
            task.state = ProcessState::Blocked(reason);
        }
    }
    schedule(context, false);
}

pub fn switch_to(
    context: &mut super::process::ProcessContext,
    next: usize,
    current_process_exited: bool,
) {
    crate::arch::task::switch_context(context, next, current_process_exited);
}

#[cfg(target_arch = "x86_64")]
pub(crate) extern "C" fn timer(_context: *mut super::process::ProcessContext) {
    crate::apic::local::eoi();
    // The LAPIC timer is enabled before the initial task table is created.
    // Do not pass an interrupt frame to the scheduler until task 0 exists;
    // there is no ProcessContext to save or restore during early boot.
    if !SCHEDULER_READY.load(Ordering::Acquire) {
        return;
    }
    x86_64::instructions::interrupts::disable();
    schedule(unsafe { &mut *_context }, false);
    TOTAL_TICKS.fetch_add(1, Ordering::Relaxed);
    x86_64::instructions::interrupts::enable();
}

pub fn schedule(context: &mut super::process::ProcessContext, current_process_exited: bool) {
    let mut max_tm = 0;
    let mut max_tid = None;
    let mut tasks = super::process::TASKS.lock();
    for tid in 0..tasks.len() {
        if tasks[tid].is_some() {
            let should_wake = matches!(
                tasks[tid].as_ref().unwrap().state,
                ProcessState::Blocked(WaitReason::WaitPid(pid))
                    if tasks.get(pid).is_none_or(Option::is_none)
            );
            if should_wake {
                tasks[tid].as_mut().unwrap().state = ProcessState::Runnable;
            }
            let process = tasks[tid].as_ref().unwrap();
            if tid != IDLE_TASK_ID
                && tid != CURRENT_TASK_ID.load(Ordering::Relaxed)
                && (max_tid.is_none() || process.tm > max_tm)
                && matches!(process.state, ProcessState::Runnable)
            {
                max_tm = process.tm;
                max_tid = Some(tid);
            }
        }
    }
    if max_tid.is_none() {
        for tid in 0..tasks.len() {
            if let Some(ref mut process) = tasks[tid] {
                process.tm = 10;
            }
        }
        for tid in 0..tasks.len() {
            if let Some(process) = tasks[tid].as_ref()
                && tid != IDLE_TASK_ID
                && matches!(process.state, ProcessState::Runnable)
                && tid != CURRENT_TASK_ID.load(Ordering::Relaxed)
            {
                max_tid = Some(tid);
                break;
            }
        }
        if max_tid.is_none() && !current_process_exited {
            let current = CURRENT_TASK_ID.load(Ordering::Relaxed);
            if tasks[current]
                .as_ref()
                .is_some_and(|task| matches!(task.state, ProcessState::Runnable))
            {
                // Keep a runnable current task rather than forcing a return to
                // PID 0 merely because its slice expired. PID 0 remains the
                // fallback for blocking/exiting paths.
                tasks[current].as_mut().unwrap().tm =
                    tasks[current].as_ref().unwrap().tm.saturating_sub(1);
                return;
            }
        }
        if max_tid.is_none() {
            // PID 0 is the idle task. It does not participate in normal blocking paths,
            // so it must remain runnable and gives schedule() a guaranteed fallback.
            debug_assert!(
                tasks
                    .get(IDLE_TASK_ID)
                    .and_then(Option::as_ref)
                    .is_some_and(|task| matches!(task.state, ProcessState::Runnable))
            );
            max_tid = Some(IDLE_TASK_ID);
        }
    }
    let max_tid = max_tid.unwrap();

    tasks[max_tid].as_mut().unwrap().tm = tasks[max_tid].as_ref().unwrap().tm.saturating_sub(1);
    drop(tasks);
    switch_to(context, max_tid, current_process_exited);
}

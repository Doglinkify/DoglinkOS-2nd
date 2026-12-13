/// Enable kernel floating-point and SIMD instructions.
pub fn init() {
    use x86_64::registers::control::{Cr0Flags, Cr4Flags};

    unsafe {
        x86_64::registers::control::Cr0::update(|f| {
            f.insert(Cr0Flags::MONITOR_COPROCESSOR);
            f.remove(Cr0Flags::EMULATE_COPROCESSOR | Cr0Flags::TASK_SWITCHED);
        });
        x86_64::registers::control::Cr4::update(|f| {
            f.insert(Cr4Flags::OSFXSR | Cr4Flags::OSXMMEXCPT_ENABLE);
        });
    }
}

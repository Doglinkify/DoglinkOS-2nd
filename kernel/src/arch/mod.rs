#[cfg(target_arch = "riscv64")]
pub mod riscv64;
#[cfg(target_arch = "x86_64")]
pub mod x86_64;

/// Kernel scheduler and hardware timer interrupt rate.
pub const TICKS_PER_SECOND: u64 = 100;

#[cfg(target_arch = "riscv64")]
pub use riscv64::{
    cpu, fpu, halt, inputdev, interrupt, memory, pci, platform_interrupts, task, uart,
};
#[cfg(target_arch = "x86_64")]
pub use x86_64::{
    cpu, fpu, halt, inputdev, interrupt, memory, pci, platform_interrupts, task, uart,
};

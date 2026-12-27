pub mod cpu;
pub mod fpu;
pub mod inputdev;
pub mod interrupt;
pub mod memory;
pub mod paging;
pub mod pci;
pub mod platform_interrupts;
pub mod syscall;
pub mod task;
pub mod uart;

pub fn halt() -> ! {
    loop {
        unsafe { core::arch::asm!("hlt", options(nomem, nostack)) };
    }
}

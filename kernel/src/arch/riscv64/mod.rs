pub mod interrupt;
pub mod memory;
pub mod uart;

pub fn halt() -> ! {
    loop {
        unsafe { core::arch::asm!("wfi", options(nomem, nostack)) };
    }
}

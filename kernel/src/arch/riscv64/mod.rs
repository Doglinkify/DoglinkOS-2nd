mod alloc;
pub mod memory;
pub mod uart;

/// Allocation-free early console formatting for RV64.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => ($crate::arch::riscv64::memory::write_fmt(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($arg:tt)*) => ($crate::print!("{}\n", format_args!($($arg)*)));
}

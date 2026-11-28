/// Shared panic implementation for all kernel architectures.
///
/// Each binary crate keeps the required `#[panic_handler]` wrapper and delegates
/// here so the diagnostic format and terminal/serial routing stay identical.
pub fn handle(info: &core::panic::PanicInfo<'_>) -> ! {
    crate::println!("panic: {info:#?}");
    crate::arch::halt()
}

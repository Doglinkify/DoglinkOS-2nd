/// Write through OpenSBI's legacy console extension.
///
/// Limine owns the active page tables during this bring-up and does not promise
/// an identity mapping for QEMU's UART MMIO page. The QEMU `virt` OpenSBI
/// firmware supports this extension, so it is the safe earliest console.
pub fn init() {}

pub fn write(byte: u8) {
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a0") byte as usize,
            in("a7") 1usize,
            options(nostack),
        );
    }
}

pub fn write_str(value: &str) {
    for byte in value.bytes() {
        write(byte);
    }
}

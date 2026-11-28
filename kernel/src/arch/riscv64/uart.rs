use core::sync::atomic::{AtomicBool, Ordering};

pub(crate) static SERIAL_OK: AtomicBool = AtomicBool::new(false);

/// Initialize the OpenSBI legacy-console backend.
pub fn init() {
    SERIAL_OK.store(true, Ordering::Relaxed);
}

/// OpenSBI's legacy console interface has no non-blocking input operation.
pub fn read() -> Option<u8> {
    None
}

/// Blocking write through OpenSBI's legacy console extension.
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

pub fn write_bytes(buf: &[u8]) {
    for &byte in buf {
        write(byte);
    }
}

pub fn write_str(value: &str) {
    write_bytes(value.as_bytes());
}

use core::sync::atomic::{AtomicBool, Ordering};

pub(crate) static SERIAL_OK: AtomicBool = AtomicBool::new(false);

/// Initialize the OpenSBI legacy-console backend.
pub fn init() {
    SERIAL_OK.store(true, Ordering::Relaxed);
}

/// Poll OpenSBI's legacy console; it returns -1 when no byte is ready.
pub fn read() -> Option<u8> {
    let result: isize;
    unsafe {
        core::arch::asm!("ecall", in("a7") 2usize, lateout("a0") result, options(nostack));
    }
    u8::try_from(result).ok()
}

/// Blocking write through OpenSBI's legacy console extension.
pub fn write(byte: u8) {
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") byte as usize => _,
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

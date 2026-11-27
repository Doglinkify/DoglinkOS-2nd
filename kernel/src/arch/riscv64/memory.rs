use super::uart;

pub fn init() {
    crate::mm::init();
    heap_test();
}

fn heap_test() {
    use ::alloc::alloc::{alloc, dealloc};
    use core::alloc::Layout;

    let layout = Layout::from_size_align(64, 16).unwrap();
    let address = unsafe { alloc(layout) };
    assert!(!address.is_null(), "mm: heap allocation test failed");
    unsafe {
        address.write_bytes(0xa5, layout.size());
        dealloc(address, layout);
    }
    crate::println!("[DEBUG] mm: heap allocation/free test passed");
}

pub fn write_fmt(args: core::fmt::Arguments<'_>) {
    struct SerialWriter;

    impl core::fmt::Write for SerialWriter {
        fn write_str(&mut self, value: &str) -> core::fmt::Result {
            uart::write_str(value);
            Ok(())
        }
    }

    let _ = core::fmt::Write::write_fmt(&mut SerialWriter, args);
}

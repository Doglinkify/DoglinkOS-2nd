/// Initialize the architecture-independent Limine memory allocator for x86_64.
pub fn init() {
    crate::mm::init();
}

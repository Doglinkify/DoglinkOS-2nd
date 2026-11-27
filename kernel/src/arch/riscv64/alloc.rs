use core::alloc::{GlobalAlloc, Layout};

/// RV64 bring-up has no memory-map or page allocator yet.  Keep allocation
/// unavailable rather than accidentally handing out invalid memory.
pub struct BootstrapAllocator;

unsafe impl GlobalAlloc for BootstrapAllocator {
    unsafe fn alloc(&self, _layout: Layout) -> *mut u8 {
        core::ptr::null_mut()
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static ALLOCATOR: BootstrapAllocator = BootstrapAllocator;

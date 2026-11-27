use super::uart;
use limine::memmap;
use limine::request::{HhdmRequest, MemmapRequest};

#[used]
#[unsafe(link_section = ".requests")]
static HHDM_REQUEST: HhdmRequest = HhdmRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
static MMAP_REQUEST: MemmapRequest = MemmapRequest::new();

pub fn init() {
    let hhdm = HHDM_REQUEST
        .response()
        .expect("mm: Limine did not provide an HHDM response");
    let memmap = MMAP_REQUEST
        .response()
        .expect("mm: Limine did not provide a memory-map response");

    let usable_mem = memmap
        .entries()
        .iter()
        .filter(|entry| entry.type_ == memmap::MEMMAP_USABLE);
    let max_address = usable_mem
        .clone()
        .next_back()
        .map(|entry| entry.base + entry.length)
        .expect("mm: Limine did not provide usable memory");
    let total_pages = max_address / PAGE_SIZE;
    let bitmap_size = bitmap_size(total_pages);

    // Keep these diagnostics byte-for-byte compatible with the existing x86_64
    // page allocator. RV64 can emit them before a heap-backed console exists.
    let managed_memory = MemorySize::from_bytes(max_address);
    crate::println!(
        "[DEBUG] mm: need to manage {} pages (aka {} {})",
        total_pages,
        managed_memory,
        managed_memory.unit
    );
    let bitmap_memory = MemorySize::from_bytes(bitmap_size);
    crate::println!(
        "[DEBUG] mm: need bitmap size of {} {}",
        bitmap_memory,
        bitmap_memory.unit
    );

    // Retain this now because the subsequent RV64 page-frame allocator will
    // use the same direct-map conversion as the x86_64 backend.
    let _ = hhdm.offset;
}

const PAGE_SIZE: u64 = 4096;

fn bitmap_size(total_pages: u64) -> u64 {
    // This is exactly PageMan::calc_size(total_pages).2 from the x86_64
    // allocator: one u64 bitmap word plus one reference-count byte per 64 pages.
    total_pages.div_ceil(64) * 8 + total_pages
}

struct MemorySize {
    whole: u64,
    tenths: u64,
    unit: &'static str,
}

impl MemorySize {
    fn from_bytes(size: u64) -> Self {
        let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
        let mut divisor = 1_u64;
        let mut level = 0;
        while level + 1 < units.len() && size / divisor > 1024 {
            divisor *= 1024;
            level += 1;
        }

        // Match the previous f32-based output's human-readable form without
        // executing floating-point instructions before an FP context exists.
        Self {
            whole: size / divisor,
            tenths: (size % divisor) * 10 / divisor,
            unit: units[level],
        }
    }
}

impl core::fmt::Display for MemorySize {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "{}.{}", self.whole, self.tenths)
    }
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

use DoglinkOS_2nd::{
    arch::{memory, uart},
    console,
};
use limine::BaseRevision;
use limine::{RequestsEndMarker, RequestsStartMarker};

#[used]
#[unsafe(link_section = ".requests")]
static BASE_REVISION: BaseRevision = BaseRevision::with_revision(2);

#[used]
#[unsafe(link_section = ".requests_start_marker")]
static START_MARKER: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[unsafe(link_section = ".requests_end_marker")]
static END_MARKER: RequestsEndMarker = RequestsEndMarker::new();

#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    uart::init();
    DoglinkOS_2nd::println!("[INFO] kmain: Limine RV64 boot reached kmain");

    if !BASE_REVISION.is_supported() {
        DoglinkOS_2nd::println!("[WARN] kmain: unsupported Limine base revision");
    } else {
        DoglinkOS_2nd::println!("[INFO] kmain: Limine base revision supported");
    }

    memory::init();
    console::init();
    DoglinkOS_2nd::println!("[INFO] kmain: RISC-V bring-up complete; waiting for interrupts");
    DoglinkOS_2nd::arch::halt()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    DoglinkOS_2nd::panic::handle(info)
}

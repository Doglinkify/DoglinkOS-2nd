//! RISC-V platform device-tree access supplied by Limine.
//!
//! This is the sole owner of Limine's `DtbRequest`; architecture drivers share
//! the parsed view through [`get`] instead of issuing duplicate boot requests.

use fdt::Fdt;
use limine::request::DtbRequest;

#[used]
#[unsafe(link_section = ".requests")]
static DTB_REQUEST: DtbRequest = DtbRequest::new();

/// Return the immutable platform device tree supplied by Limine.
pub(crate) fn get() -> Fdt<'static> {
    let dtb = DTB_REQUEST
        .response()
        .expect("dtb: Limine did not provide a device tree")
        .dtb_ptr
        .cast::<u8>();
    // The bootloader-owned DTB remains available for the kernel lifetime.
    unsafe { Fdt::from_ptr(dtb) }.expect("dtb: Limine supplied an invalid device tree")
}

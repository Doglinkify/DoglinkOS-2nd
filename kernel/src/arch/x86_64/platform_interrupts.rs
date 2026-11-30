//! x86_64 platform interrupt-controller and timer setup.

use crate::acpi::parse_madt;
use crate::apic::{io, local};
use crate::println;

/// Initialize the local timer/interrupt controller and the platform I/O APIC.
///
/// The IDT must already be installed by `arch::interrupt::init` before this
/// enables the Local APIC timer.
pub fn init() {
    local::init();
    let lapic_id = local::lapic_id() as u8;
    println!("[DEBUG] platform_interrupts: local APIC id is {lapic_id}");
    io::init(parse_madt(), lapic_id);
}

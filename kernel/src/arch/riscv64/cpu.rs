//! RISC-V CPU and platform identification from the bootloader-supplied DTB.
//!
//! RISC-V has no architectural equivalent of x86 CPUID vendor and brand-name
//! leaves. Platform and hart properties are therefore reported from the device
//! tree supplied by firmware.

use crate::println;

pub fn show_cpu_info() {
    let fdt = super::dtb::get();
    let root = fdt.root();

    if let Some(model) = root.property("model").and_then(property_str) {
        println!("[INFO] cpu: Platform model: {model}");
    }
    for value in root.compatible().all() {
        println!("[INFO] cpu: Platform compatible: {value}");
    }

    let mut found = false;
    for node in fdt.all_nodes().filter(|node| node.name.starts_with("cpu@")) {
        found = true;
        let hart_id = node
            .reg()
            .and_then(|mut regions| regions.next())
            .map(|region| region.starting_address as usize);
        let isa = node.property("riscv,isa").and_then(property_str);

        match (hart_id, isa) {
            (Some(hart_id), Some(isa)) => {
                println!("[INFO] cpu: Hart {hart_id}: ISA: {isa}");
            }
            (Some(hart_id), None) => println!("[INFO] cpu: Hart {hart_id}"),
            (None, Some(isa)) => println!("[INFO] cpu: {}: ISA: {isa}", node.name),
            (None, None) => println!("[INFO] cpu: {}", node.name),
        }

        if let Some(compatible) = node.compatible() {
            for value in compatible.all() {
                println!("[INFO] cpu: {} compatible: {value}", node.name);
            }
        }
    }

    if !found {
        println!("[INFO] cpu: no CPU nodes found in DTB");
    }
}

fn property_str(property: fdt::node::NodeProperty<'_>) -> Option<&str> {
    core::str::from_utf8(property.value)
        .ok()?
        .strip_suffix('\0')
}

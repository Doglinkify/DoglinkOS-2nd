use alloc::vec::Vec;

use crate::arch::riscv64::dtb;
use crate::pcie::enumrate::ConfigRegion;

pub fn config_regions() -> Vec<ConfigRegion> {
    let fdt = dtb::get();

    fdt.all_nodes()
        .filter_map(|node| {
            let is_pci_host = node.compatible().is_some_and(|compatible| {
                compatible
                    .all()
                    .any(|value| value == "pci-host-ecam-generic")
            });
            if !is_pci_host {
                return None;
            }

            let base = node.reg()?.next()?.starting_address as u64;
            let bus_range = node.property("bus-range")?;
            if bus_range.value.len() != 8 {
                return None;
            }
            let bus_start = u32::from_be_bytes(bus_range.value[0..4].try_into().ok()?) as u8;
            let bus_end = u32::from_be_bytes(bus_range.value[4..8].try_into().ok()?) as u8;
            (bus_start <= bus_end).then_some(ConfigRegion {
                physical_address: base,
                bus_start,
                bus_end,
            })
        })
        .collect()
}

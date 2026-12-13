use alloc::vec::Vec;

use crate::acpi::PCI_CONFIG_REGIONS;
use crate::pcie::enumrate::ConfigRegion;

pub fn config_regions() -> Vec<ConfigRegion> {
    PCI_CONFIG_REGIONS
        .iter()
        .map(|region| ConfigRegion {
            physical_address: region.physical_address as u64,
            bus_start: *region.bus_range.start(),
            bus_end: *region.bus_range.end(),
        })
        .collect()
}

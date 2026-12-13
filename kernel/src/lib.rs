#![no_std]
#![cfg_attr(target_arch = "x86_64", feature(abi_x86_interrupt))]
#![cfg_attr(target_arch = "x86_64", feature(str_from_raw_parts))]
#![allow(non_snake_case)]
#![allow(clippy::result_unit_err)]
#![allow(clippy::len_without_is_empty)]
#![allow(clippy::missing_safety_doc)]
#![allow(clippy::too_many_arguments)]

extern crate alloc;

pub mod arch;
pub mod mm;
pub mod panic;

// Platform-specific subsystems remain behind their architecture boundary;
// AHCI is exposed by blockdev on every architecture with PCI/MMIO support.
#[cfg(target_arch = "x86_64")]
pub mod acpi;
#[cfg(target_arch = "x86_64")]
pub mod apic;
pub mod blockdev;
pub mod cmdline;
pub mod console;
#[cfg(target_arch = "x86_64")]
pub mod cpu;
pub mod inputdev;
#[cfg(target_arch = "x86_64")]
pub mod net;
pub mod pcie;
#[cfg(target_arch = "x86_64")]
pub mod power;
#[cfg(target_arch = "x86_64")]
pub mod rtc;
#[cfg(target_arch = "x86_64")]
pub mod sound;
pub mod stdio;
#[cfg(target_arch = "x86_64")]
pub mod task;
#[cfg(target_arch = "x86_64")]
pub mod vfs;
#[cfg(target_arch = "x86_64")]
pub mod xhci;

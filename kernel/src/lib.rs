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

// The existing kernel implementation is the x86_64/PC backend. Keep it out
// of the RV64 bring-up build until its architecture boundaries are extracted.
#[cfg(target_arch = "x86_64")]
pub mod acpi;
#[cfg(target_arch = "x86_64")]
pub mod apic;
#[cfg(target_arch = "x86_64")]
pub mod blockdev;
#[cfg(target_arch = "x86_64")]
pub mod cmdline;
#[cfg(target_arch = "x86_64")]
pub mod console;
#[cfg(target_arch = "x86_64")]
pub mod cpu;
#[cfg(target_arch = "x86_64")]
pub mod inputdev;
#[cfg(target_arch = "x86_64")]
pub mod int;
#[cfg(target_arch = "x86_64")]
pub mod mm;
#[cfg(target_arch = "x86_64")]
pub mod net;
#[cfg(target_arch = "x86_64")]
pub mod pcie;
#[cfg(target_arch = "x86_64")]
pub mod power;
#[cfg(target_arch = "x86_64")]
pub mod rtc;
#[cfg(target_arch = "x86_64")]
pub mod sound;
#[cfg(target_arch = "x86_64")]
pub mod stdio;
#[cfg(target_arch = "x86_64")]
pub mod task;
#[cfg(target_arch = "x86_64")]
pub mod vfs;
#[cfg(target_arch = "x86_64")]
pub mod xhci;

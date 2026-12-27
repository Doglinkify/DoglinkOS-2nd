pub mod ahci;
pub mod nvme;
#[cfg(target_arch = "x86_64")]
pub mod partition;
#[cfg(target_arch = "x86_64")]
pub mod ramdisk;
pub mod usb;

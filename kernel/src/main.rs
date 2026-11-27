#![no_std]
#![no_main]

#[cfg(target_arch = "x86_64")]
mod main_x86_64;

#[cfg(target_arch = "riscv64")]
mod main_riscv64;

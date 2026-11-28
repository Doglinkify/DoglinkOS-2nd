#![no_std]
#![no_main]

use DoglinkOS_2nd::arch::memory::init as init_mm;
use DoglinkOS_2nd::console::init as init_console;
use DoglinkOS_2nd::println;
use limine::{BaseRevision, RequestsEndMarker, RequestsStartMarker};

#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::acpi::parse_madt;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::apic::{io::init as init_ioapic, local::init as init_lapic};
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::blockdev::ahci::init as init_ahci;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::blockdev::nvme::init as init_nvme;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::cpu::show_cpu_info;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::inputdev::init as init_inputdev;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::int::init as init_interrupt;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::mm::dma::test as test_dma;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::mm::page_alloc::test as test_page_alloc;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::net::init as init_net;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::pcie::enumrate::{doit, test as test_pcie};

#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::task::{init as init_task, init_sse, reset_gdt};
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::vfs::init as init_vfs;
#[cfg(target_arch = "x86_64")]
use DoglinkOS_2nd::xhci::{init as init_xhci, test as test_xhci};
#[cfg(target_arch = "x86_64")]
use core::arch::asm;

#[used]
#[unsafe(link_section = ".requests")]
static BASE_REVISION: BaseRevision = BaseRevision::with_revision(2);

/// Define the start and end markers for Limine requests.
#[used]
#[unsafe(link_section = ".requests_start_marker")]
static START_MARKER: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[unsafe(link_section = ".requests_end_marker")]
static END_MARKER: RequestsEndMarker = RequestsEndMarker::new();

#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    assert!(BASE_REVISION.is_supported());

    init_mm();
    init_console();
    println!(
        r"  ____                   _   _           _       ___    ____            ____                _
|  _ \    ___     __ _  | | (_)  _ __   | | __  / _ \  / ___|          |___ \   _ __     __| |
| | | |  / _ \   / _` | | | | | | '_ \  | |/ / | | | | \___ \   _____    __) | | '_ \   / _` |
| |_| | | (_) | | (_| | | | | | | | | | |   <  | |_| |  ___) | |_____|  / __/  | | | | | (_| |
|____/   \___/   \__, | |_| |_| |_| |_| |_|\_\  \___/  |____/          |_____| |_| |_|  \__,_|
                 |___/"
    );

    #[cfg(target_arch = "x86_64")]
    x86_64_main();

    #[cfg(target_arch = "riscv64")]
    {
        DoglinkOS_2nd::println!("[INFO] kmain: RISC-V bring-up complete; waiting for interrupts");
        DoglinkOS_2nd::arch::halt()
    }
}

#[cfg(target_arch = "x86_64")]
fn x86_64_main() -> ! {
    reset_gdt();
    init_interrupt();
    init_lapic();
    let lapic_id = DoglinkOS_2nd::apic::local::lapic_id() as u8;
    println!("[DEBUG] kmain: local apic id is {lapic_id}");
    init_ioapic(parse_madt(), lapic_id);
    init_inputdev();
    DoglinkOS_2nd::inputdev::test();
    init_ahci();
    init_nvme();
    show_cpu_info();
    show_pcie_info();
    test_pcie();
    test_page_alloc();
    test_dma();
    test_xhci();
    init_xhci();
    init_net();
    init_vfs();
    init_sse();
    init_task();

    let fork_result: u64;
    unsafe {
        asm!(
            "int 0x80",
            in("rax") 2,
            out("rcx") fork_result,
        );
        if fork_result == 0 {
            asm!(
                "int 0x80",
                in("rax") 3,
                in("rdi") "/sbin/doglinked".as_ptr(),
                in("rcx") "/sbin/doglinked".len(),
            );
            unreachable!();
        } else {
            asm!(
                "int 0x80",
                in("rax") 11,
                in("rdi") 10,
                out("rcx") _,
            );
            if !DoglinkOS_2nd::vfs::has_cmdline_flag("ps2_poll") {
                idle();
            } else {
                loop {
                    DoglinkOS_2nd::inputdev::poll_once();
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn show_pcie_info() {
    doit(|bus, device, function, config| {
        let vendor_id = config.vendor_id;
        let device_id = config.device_id;
        println!(
            "[INFO] kmain: found PCIe device: {:02x}:{:02x}.{} {:02x}{:02x}: {:04x}:{:04x}",
            bus, device, function, config.class_code, config.subclass, vendor_id, device_id
        );
    });
    let mut cnt = 0;
    doit(|_, _, _, _| cnt += 1);
    println!("[INFO] kmain: total {cnt} PCIe devices");
}

#[panic_handler]
fn rust_panic(info: &core::panic::PanicInfo) -> ! {
    DoglinkOS_2nd::panic::handle(info)
}

#[cfg(target_arch = "x86_64")]
fn idle() -> ! {
    loop {
        DoglinkOS_2nd::xhci::poll();
        unsafe { asm!("hlt") };
    }
}

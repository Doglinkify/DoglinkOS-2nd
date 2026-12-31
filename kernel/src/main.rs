#![no_std]
#![no_main]

use DoglinkOS_2nd::acpi::parse_madt;
use DoglinkOS_2nd::apic::{io::init as init_ioapic, local::init as init_lapic};
use DoglinkOS_2nd::blockdev::ahci::init as init_ahci;
use DoglinkOS_2nd::blockdev::nvme::init as init_nvme;
use DoglinkOS_2nd::console::init as init_console;
use DoglinkOS_2nd::cpu::show_cpu_info;
use DoglinkOS_2nd::inputdev::init as init_inputdev;
use DoglinkOS_2nd::int::init as init_interrupt;
use DoglinkOS_2nd::mm::dma::test as test_dma;
use DoglinkOS_2nd::mm::init as init_mm;
use DoglinkOS_2nd::mm::page_alloc::test as test_page_alloc;
use DoglinkOS_2nd::net::init as init_net;
use DoglinkOS_2nd::pcie::enumrate::doit;
use DoglinkOS_2nd::pcie::enumrate::test as test_pcie;
use DoglinkOS_2nd::println;
use DoglinkOS_2nd::task::{init as init_task, init_sse, reset_gdt};
use DoglinkOS_2nd::vfs::init as init_vfs;
use DoglinkOS_2nd::virtio_gpu;
use DoglinkOS_2nd::xhci::init as init_xhci;
use DoglinkOS_2nd::xhci::test as test_xhci;
use core::arch::asm;
use limine::BaseRevision;
use limine::{RequestsEndMarker, RequestsStartMarker};

#[used]
#[unsafe(link_section = ".requests")]
static BASE_REVISION: BaseRevision = BaseRevision::with_revision(2);

/// Define the stand and end markers for Limine requests.
#[used]
#[unsafe(link_section = ".requests_start_marker")]
static _START_MARKER: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[unsafe(link_section = ".requests_end_marker")]
static _END_MARKER: RequestsEndMarker = RequestsEndMarker::new();

#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    assert!(BASE_REVISION.is_supported());
    init_mm();
    let gpu = virtio_gpu::init();
    init_console();
    match gpu {
        Ok(Some(display)) => {
            println!(
                "[INFO] virtio-gpu: 2D scanout initialized ({}x{}, {} output(s), {} EDID)",
                display.width, display.height, display.scanouts, display.edid,
            );
            if let Some((capset, version)) = display.virgl {
                println!(
                    "[INFO] virtio-gpu: VirGL render/readback passed (capset {capset}, version {version})"
                );
            }
            match display.venus {
                Some(Ok(info)) => println!(
                    "[INFO] virtio-gpu: Venus Vulkan instance/enumeration passed (API {}.{}.{}, {} physical device(s), {} MiB host-visible)",
                    (info.api_version >> 22) & 0x7f,
                    (info.api_version >> 12) & 0x3ff,
                    info.api_version & 0xfff,
                    info.physical_devices,
                    info.host_visible_bytes >> 20,
                ),
                Some(Err(error)) => {
                    println!("[WARN] virtio-gpu: Venus smoke test unavailable: {error:?}")
                }
                None => {}
            }
        }
        Ok(None) => {}
        Err(error) => println!("[WARN] virtio-gpu: initialization failed: {error:?}"),
    }
    println!(
        r"  ____                   _   _           _       ___    ____            ____                _
|  _ \    ___     __ _  | | (_)  _ __   | | __  / _ \  / ___|          |___ \   _ __     __| |
| | | |  / _ \   / _` | | | | | | '_ \  | |/ / | | | | \___ \   _____    __) | | '_ \   / _` |
| |_| | | (_) | | (_| | | | | | | | | | |   <  | |_| |  ___) | |_____|  / __/  | | | | | (_| |
|____/   \___/   \__, | |_| |_| |_| |_| |_|\_\  \___/  |____/          |_____| |_| |_|  \__,_|
                 |___/"
    );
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
    const INIT: &str = "/sbin/doglinked";
    unsafe {
        // Both continuations share the boot stack until exec gives PID 1 a user stack.
        asm!(
            "mov eax, 2",
            "int 0x80",
            "test rcx, rcx",
            "jnz 2f",
            "mov ecx, {init_len}",
            "mov eax, 3",
            "int 0x80",
            "mov eax, 4",
            "int 0x80",
            "ud2",
            "2:",
            "mov eax, 11",
            "mov edi, 10",
            "int 0x80",
            init_len = const INIT.len(),
            inlateout("rdi") INIT.as_ptr() => _,
            out("rax") _,
            out("rcx") _,
        );
    }
    if !DoglinkOS_2nd::vfs::has_cmdline_flag("ps2_poll") {
        idle();
    } else {
        loop {
            DoglinkOS_2nd::inputdev::poll_once();
            virtio_gpu::poll();
        }
    }
}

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
    println!("panic: {:#?}", info);
    hang();
}

#[allow(clippy::empty_loop)]
fn hang() -> ! {
    loop {}
}

fn idle() -> ! {
    loop {
        // DoglinkOS_2nd::net::poll();
        DoglinkOS_2nd::xhci::poll();
        virtio_gpu::poll();
        // Polling consumes only a bounded event batch.  Sleeping until the
        // next hardware interrupt avoids burning a core when no USB device is
        // present; USB event delivery remains polling-only until MSI support.
        unsafe { asm!("hlt") };
    }
}

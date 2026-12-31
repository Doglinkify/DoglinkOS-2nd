//! RISC-V supervisor timer and PLIC setup discovered from Limine's DTB.

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use fdt::Fdt;
use limine::request::BspHartidRequest;

const SUPERVISOR_EXTERNAL_INTERRUPT: u32 = 9;
const PLIC_PRIORITY_BASE: usize = 0;
const PLIC_ENABLE_BASE: usize = 0x2000;
const PLIC_ENABLE_CONTEXT_STRIDE: usize = 0x80;
const PLIC_CONTEXT_BASE: usize = 0x20_0000;
const PLIC_CONTEXT_STRIDE: usize = 0x1000;
const PLIC_THRESHOLD: usize = 0;
const PLIC_CLAIM_COMPLETE: usize = 4;

#[used]
#[unsafe(link_section = ".requests")]
static BSP_HARTID_REQUEST: BspHartidRequest = BspHartidRequest::new();

static PLIC_BASE: AtomicUsize = AtomicUsize::new(0);
static PLIC_CONTEXT: AtomicUsize = AtomicUsize::new(0);
static TIMER_INTERVAL: AtomicU64 = AtomicU64::new(0);
const MAX_PLIC_SOURCES: usize = 1024;
static HANDLERS: spin::Mutex<[Option<fn()>; MAX_PLIC_SOURCES]> =
    spin::Mutex::new([None; MAX_PLIC_SOURCES]);

/// Discover the PLIC and BSP's supervisor context from the Limine DTB, then
/// configure the Sstc timer and PLIC for supervisor-mode interrupts.
///
/// The trap vector and supervisor interrupt bits must already have been set by
/// `arch::interrupt::init` before calling this function.
pub fn init() {
    let fdt = crate::arch::riscv64::dtb::get();
    let hart_id = BSP_HARTID_REQUEST
        .response()
        .expect("platform_interrupts: Limine did not provide the BSP hart ID")
        .bsp_hartid as usize;

    let plic = discover_plic(&fdt, hart_id)
        .expect("platform_interrupts: no PLIC supervisor context for the BSP hart in the DTB");
    let plic_base = crate::mm::phys_to_virt(plic.physical_base as u64) as usize;
    PLIC_BASE.store(plic_base, Ordering::Release);
    PLIC_CONTEXT.store(plic.context, Ordering::Release);
    configure_plic(plic_base, plic.context, plic.sources);

    let timer_interval = discover_timebase_frequency(&fdt)
        .expect("platform_interrupts: DTB has no valid /cpus timebase-frequency")
        .checked_div(crate::arch::TICKS_PER_SECOND)
        .filter(|interval| *interval != 0)
        .expect("platform_interrupts: DTB timebase-frequency is too low");
    TIMER_INTERVAL.store(timer_interval, Ordering::Release);
    rearm_timer();

    crate::println!(
        "[INFO] platform_interrupts: Sstc timer set to {} Hz; PLIC at {:#x}, context {}",
        crate::arch::TICKS_PER_SECOND,
        plic.physical_base,
        plic.context,
    );
}

pub fn handle_timer_interrupt(context: &mut crate::arch::task::ProcessContext) {
    rearm_timer();
    crate::task::sched::TOTAL_TICKS.fetch_add(1, Ordering::Relaxed);
    // PID 0 is a real S-mode task. Its timer interrupt must be able to select
    // PID 1 just like a user-mode timer interrupt can select another task.
    crate::task::sched::schedule(context, false);
}

pub fn handle_external_interrupt() {
    let base = PLIC_BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let context = PLIC_CONTEXT.load(Ordering::Acquire);
    let claim = context_base(base, context) + PLIC_CLAIM_COMPLETE;
    let source = unsafe { read_volatile(claim as *const u32) };
    if source != 0 {
        if let Some(handler) = HANDLERS
            .lock()
            .get(source as usize)
            .and_then(|handler| *handler)
        {
            handler();
        }
        unsafe { write_volatile(claim as *mut u32, source) };
    }
}

/// Register a PLIC source after platform initialization.
///
/// The handler executes in supervisor external-interrupt context and therefore
/// must not sleep or allocate.
pub fn register_handler(source: u32, handler: fn()) {
    assert!(
        (source as usize) < MAX_PLIC_SOURCES,
        "platform_interrupts: PLIC source out of range"
    );
    let base = PLIC_BASE.load(Ordering::Acquire);
    assert_ne!(base, 0, "platform_interrupts: PLIC is not initialized");
    HANDLERS.lock()[source as usize] = Some(handler);
    unsafe {
        write_volatile(
            (base + PLIC_PRIORITY_BASE + source as usize * size_of::<u32>()) as *mut u32,
            1,
        );
        let context = PLIC_CONTEXT.load(Ordering::Acquire);
        let enable = base + PLIC_ENABLE_BASE + context * PLIC_ENABLE_CONTEXT_STRIDE;
        let word = source as usize / 32;
        let bit = source as usize % 32;
        let address = (enable + word * size_of::<u32>()) as *mut u32;
        write_volatile(address, read_volatile(address) | (1 << bit));
    }
}

fn rearm_timer() {
    let interval = TIMER_INTERVAL.load(Ordering::Acquire);
    assert_ne!(
        interval, 0,
        "platform_interrupts: Sstc timer is not initialized"
    );
    let now: u64;
    unsafe {
        asm!("rdtime {now}", now = out(reg) now, options(nomem, nostack));
        asm!("csrw stimecmp, {deadline}", deadline = in(reg) now.wrapping_add(interval), options(nomem, nostack));
    }
}

fn configure_plic(base: usize, context: usize, sources: usize) {
    // No device driver owns an external source yet. Disable every source for
    // this context, but set its threshold so later drivers can enable sources.
    let enable = base + PLIC_ENABLE_BASE + context * PLIC_ENABLE_CONTEXT_STRIDE;
    for word in 0..sources.div_ceil(32) {
        unsafe { write_volatile((enable + word * size_of::<u32>()) as *mut u32, 0) };
    }
    unsafe {
        write_volatile(
            (context_base(base, context) + PLIC_THRESHOLD) as *mut u32,
            0,
        )
    };
}

fn context_base(base: usize, context: usize) -> usize {
    base + PLIC_CONTEXT_BASE + context * PLIC_CONTEXT_STRIDE
}

struct Plic {
    physical_base: usize,
    context: usize,
    sources: usize,
}

fn discover_plic(fdt: &Fdt<'_>, hart_id: usize) -> Option<Plic> {
    let cpu = fdt.all_nodes().find(|node| {
        node.name.starts_with("cpu@")
            && node
                .reg()
                .and_then(|mut regions| regions.next())
                .is_some_and(|region| region.starting_address as usize == hart_id)
    })?;
    let cpu_phandle = cpu
        .children()
        .find(|node| node.property("interrupt-controller").is_some())?
        .property("phandle")?
        .as_usize()?;

    let plic = fdt.all_nodes().find(|node| {
        node.compatible().is_some_and(|compatible| {
            compatible
                .all()
                .any(|value| matches!(value, "riscv,plic0" | "sifive,plic-1.0.0"))
        })
    })?;
    let physical_base = plic.reg()?.next()?.starting_address as usize;
    let sources = plic
        .property("riscv,ndev")
        .and_then(|property| property.as_usize())?;
    let interrupts = plic.property("interrupts-extended")?.value;
    let mut offset = 0;
    let mut context = 0;
    let context = loop {
        let phandle = read_cell(interrupts, offset)?;
        offset += size_of::<u32>();
        let interrupt_cells = fdt.find_phandle(phandle as u32)?.interrupt_cells()?;
        let interrupt = read_cell(interrupts, offset)?;
        if phandle as usize == cpu_phandle
            && interrupt_cells == 1
            && interrupt == SUPERVISOR_EXTERNAL_INTERRUPT
        {
            break context;
        }
        offset = offset.checked_add(interrupt_cells * size_of::<u32>())?;
        context += 1;
    };

    Some(Plic {
        physical_base,
        context,
        sources,
    })
}

fn read_cell(data: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = data
        .get(offset..offset.checked_add(size_of::<u32>())?)?
        .try_into()
        .ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn discover_timebase_frequency(fdt: &Fdt<'_>) -> Option<u64> {
    fdt.find_node("/cpus")?
        .property("timebase-frequency")?
        .as_usize()
        .map(|frequency| frequency as u64)
}

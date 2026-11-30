use crate::arch::TICKS_PER_SECOND;
use crate::mm::phys_to_virt;
use crate::println;
use crate::rtc::{perform_sleep as rtc_perform_sleep, prepare_sleep as rtc_prepare_sleep};
use spin::Mutex;
use x2apic::lapic::{LocalApic, LocalApicBuilder, TimerDivide, TimerMode, xapic_base};

struct WrappedLocalApic(LocalApic);

unsafe impl Send for WrappedLocalApic {}

static LAPIC: Mutex<Option<WrappedLocalApic>> = Mutex::new(None);

fn disable_pic() {
    unsafe {
        x86_64::instructions::port::PortWriteOnly::new(0x21).write(0xffu8);
        x86_64::instructions::port::PortWriteOnly::new(0xA1).write(0xffu8);
    }
}

pub fn init() {
    println!("[INFO] lapic: init() called");
    disable_pic(); // IMPORTANT
    let apic_phys_addr = unsafe { xapic_base() };
    let mut lapic = LocalApicBuilder::new()
        .timer_vector(32)
        .error_vector(33)
        .spurious_vector(34)
        .set_xapic_base(phys_to_virt(apic_phys_addr))
        .build()
        .unwrap();
    unsafe {
        lapic.enable();
        lapic.set_timer_mode(TimerMode::Periodic);
        lapic.set_timer_divide(TimerDivide::Div2);
        rtc_prepare_sleep();
        lapic.enable_timer();
        lapic.set_timer_initial(0xffffffffu32);
        rtc_perform_sleep();
        lapic.disable_timer();
        let count = (0xffffffffu32 - lapic.timer_current()) / TICKS_PER_SECOND as u32;
        println!("[INFO] lapic: timer initial is {count}");
        lapic.enable_timer();
        lapic.set_timer_initial(count);
        *LAPIC.lock() = Some(WrappedLocalApic(lapic));
    }
    println!("[INFO] lapic: it didn't crash!");
}

pub fn eoi() {
    unsafe {
        (*LAPIC.lock()).as_mut().unwrap().0.end_of_interrupt();
    }
}

pub fn lapic_id() -> u32 {
    unsafe { (*LAPIC.lock()).as_ref().unwrap().0.id() }
}

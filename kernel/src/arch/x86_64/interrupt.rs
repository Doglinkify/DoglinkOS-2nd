use crate::println;
use core::arch::naked_asm;
use spin::Lazy;
use x86_64::PrivilegeLevel;
use x86_64::structures::idt::InterruptDescriptorTable;
use x86_64::structures::idt::InterruptStackFrame;
use x86_64::structures::idt::PageFaultErrorCode;

pub static IDT: Lazy<InterruptDescriptorTable> = Lazy::new(|| {
    let mut temp = InterruptDescriptorTable::new();
    temp[32].set_handler_fn(handler1);
    temp[33].set_handler_fn(handler2);
    temp[34].set_handler_fn(handler3);
    if !crate::vfs::has_cmdline_flag("ps2_poll") {
        temp[36].set_handler_fn(handler4);
        temp[47].set_handler_fn(handler4);
    }
    // Keep the xHCI MSI vector separate from the timer, LAPIC error/spurious,
    // and legacy PS/2 vectors above.  The handler only acknowledges hardware;
    // xHCI event parsing remains in the non-interrupt polling path.
    temp[XHCI_MSI_VECTOR].set_handler_fn(xhci_handler);
    temp[0x80]
        .set_handler_fn(crate::arch::x86_64::syscall::syscall_handler)
        .set_privilege_level(PrivilegeLevel::Ring3);
    temp.page_fault.set_handler_fn(handler5);
    temp.general_protection_fault.set_handler_fn(handler6);
    temp
});

/// MSI vector reserved for xHCI.
pub const XHCI_MSI_VECTOR: u8 = 0x50;

pub fn init() {
    // IDT gates capture the active code-segment selector, so install the
    // kernel GDT and TSS before constructing/loading the IDT.
    crate::arch::task::init_privilege_transition_cpu();
    println!("[INFO] interrupt: init() called");
    IDT.load();
    println!("[INFO] interrupt: it didn't crash!");
}

#[unsafe(naked)]
pub extern "x86-interrupt" fn handler1(_: InterruptStackFrame) {
    naked_asm!(
        "push r15",
        "push r14",
        "push r13",
        "push r12",
        "push r11",
        "push r10",
        "push r9",
        "push r8",
        "push rdi",
        "push rbp",
        "push rsi",
        "push rdx",
        "push rcx",
        "push rbx",
        "push rax",
        // Fifteen registers are saved, so the hardware frame starts at +120.
        // User-mode timer interrupts do not switch tasks here: preserve their
        // hardware frame and return directly after acknowledging the LAPIC.
        "test byte ptr [rsp + 128], 3",
        "jnz 4f",
        "lea rax, [rsp + 144]",
        "mov [rsp + 144], rax",
        "mov qword ptr [rsp + 152], 0x10",
        "2:",
        "mov rdi, rsp",
        "call {timer}",
        // A user target already has the complete five-slot frame.
        "test byte ptr [rsp + 128], 3",
        "jnz 3f",
        // For a CPL0 target, iretq will not load RSP. Copy the 15 registers
        // plus RIP/CS/RFLAGS to the target kernel stack. The destination is
        // 144 bytes below the post-iret stack pointer.
        "mov rdi, rsp",
        "mov rax, [rdi + 144]",
        "sub rax, 144",
        "mov rsi, rdi",
        "mov rdi, rax",
        "mov rcx, 18",
        "rep movsq",
        "mov rsp, rax",
        "3:",
        "pop rax",
        "pop rbx",
        "pop rcx",
        "pop rdx",
        "pop rsi",
        "pop rbp",
        "pop rdi",
        "pop r8",
        "pop r9",
        "pop r10",
        "pop r11",
        "pop r12",
        "pop r13",
        "pop r14",
        "pop r15",
        "iretq",
        "4:",
        "pop rax",
        "pop rbx",
        "pop rcx",
        "pop rdx",
        "pop rsi",
        "pop rbp",
        "pop rdi",
        "pop r8",
        "pop r9",
        "pop r10",
        "pop r11",
        "pop r12",
        "pop r13",
        "pop r14",
        "pop r15",
        "iretq",
        timer = sym crate::task::sched::timer,
    )
}

pub extern "x86-interrupt" fn handler2(_: InterruptStackFrame) {
    println!("error interrupt");
}

pub extern "x86-interrupt" fn handler3(_: InterruptStackFrame) {
    println!("spurious interrupt");
}

pub extern "x86-interrupt" fn handler4(_: InterruptStackFrame) {
    super::inputdev::interrupt_handler();
    crate::apic::local::eoi();
}

pub extern "x86-interrupt" fn xhci_handler(_: InterruptStackFrame) {
    crate::xhci::interrupt_handler();
    crate::apic::local::eoi();
}

#[allow(clippy::empty_loop)]
pub extern "x86-interrupt" fn handler5(f: InterruptStackFrame, code: PageFaultErrorCode) {
    match f.code_segment.rpl() {
        PrivilegeLevel::Ring0 => super::paging::do_kernel_page_fault(f.instruction_pointer, code),
        PrivilegeLevel::Ring3 => super::paging::do_user_page_fault(f.instruction_pointer, code),
        _ => unreachable!(), // Ring1 and Ring2 is unused in this kernel
    }
}

#[allow(clippy::empty_loop)]
pub extern "x86-interrupt" fn handler6(f: InterruptStackFrame, c: u64) {
    println!(
        "general protection fault, caused by instruction at {:?}, code: {}",
        f.instruction_pointer, c
    );
    loop {}
}

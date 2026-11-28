mod framebuffer;

use alloc::boxed::Box;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};
use crossbeam_queue::ArrayQueue;
use framebuffer::{FRAMEBUFFER_REQUEST, FrameBuffer};
use os_terminal::{Terminal, font::BitmapFont};
use spin::{Lazy, Mutex};

pub static FRAMEBUFFER: Lazy<FrameBuffer> = Lazy::new(|| {
    let framebuffer_response = FRAMEBUFFER_REQUEST.response().unwrap();
    let framebuffer = framebuffer_response.framebuffers()[0];
    FrameBuffer::from_limine(framebuffer)
});

pub static TERMINAL: Lazy<Mutex<Terminal<FrameBuffer>>> = Lazy::new(|| {
    let mut terminal = Terminal::new(*FRAMEBUFFER, Box::new(BitmapFont));
    terminal.set_history_size(200);
    terminal.set_crnl_mapping(true);
    terminal.set_pty_writer(Box::new(|s| {
        for b in s.as_bytes() {
            ECHO_BUFFER.force_push(*b);
        }
    }));
    Mutex::new(terminal)
});

pub static ECHO_BUFFER: Lazy<ArrayQueue<u8>> = Lazy::new(|| ArrayQueue::new(128));

pub static INPUT_BUFFER: Lazy<ArrayQueue<u8>> = Lazy::new(|| ArrayQueue::new(128));

pub static ECHO_FLAG: AtomicBool = AtomicBool::new(true);

/// Becomes true only after the allocator-backed terminal has been initialized.
/// Before that, formatted output is safely routed to the architecture UART alone.
static TERMINAL_READY: AtomicBool = AtomicBool::new(false);

/// Initialize the hardware serial backend and, when firmware supplied one,
/// the framebuffer terminal.
pub fn init() {
    crate::arch::uart::init();
    crate::stdio::init();

    let framebuffer_available = FRAMEBUFFER_REQUEST
        .response()
        .is_some_and(|response| !response.framebuffers().is_empty());
    if framebuffer_available {
        Lazy::force(&TERMINAL);
        TERMINAL_READY.store(true, Ordering::Release);
    } else {
        crate::println!("[WARN] console: Limine supplied no framebuffer; TTY backend disabled");
    }
}

fn terminal_ready() -> bool {
    TERMINAL_READY.load(Ordering::Acquire)
}

fn write_terminal(buf: &[u8]) {
    if terminal_ready() {
        TERMINAL.lock().process(buf);
    }
}

fn write_serial(buf: &[u8]) {
    if crate::arch::uart::SERIAL_OK.load(Ordering::Relaxed) {
        crate::arch::uart::write_bytes(buf);
    }
}

fn tty_enabled() -> bool {
    terminal_ready() && crate::stdio::tty_enabled()
}

fn serial_enabled() -> bool {
    crate::stdio::serial_enabled()
}

pub fn write_stdout(buf: &[u8]) {
    if tty_enabled() {
        write_terminal(buf);
    }
    if serial_enabled() {
        write_serial(buf);
    }
}

pub fn write_stderr(buf: &[u8]) {
    if tty_enabled() && terminal_ready() {
        let mut terminal = TERMINAL.lock();
        terminal.process(b"\x1b[31m");
        terminal.process(buf);
        terminal.process(b"\x1b[0m");
    }
    if serial_enabled() {
        write_serial(buf);
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => ($crate::console::_print(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($arg:tt)*) => ($crate::print!("{}\n", format_args!($($arg)*)));
}

#[macro_export]
macro_rules! dbg {
    () => {
        $crate::println!("[DEBUG] [{}:{}:{}]", file!(), line!(), column!());
    };
}

pub fn _print(args: core::fmt::Arguments) {
    struct Stdout;
    impl Write for Stdout {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            write_stdout(s.as_bytes());
            Ok(())
        }
    }
    let _ = Stdout.write_fmt(args);
}

pub fn write(buf: &[u8]) {
    write_stdout(buf);
}

pub fn write_err(buf: &[u8]) {
    write_stderr(buf);
}

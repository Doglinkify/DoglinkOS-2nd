use core::sync::atomic::{AtomicU8, Ordering};

use crate::{
    arch::uart,
    console::{self, ECHO_FLAG},
};

#[repr(u8)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum Mode {
    None = 0,
    Serial = 1,
    Tty = 2,
    SerialTty = 3,
}

static MODE: AtomicU8 = AtomicU8::new(Mode::SerialTty as u8);

fn parse_mode(value: &str) -> Option<Mode> {
    match value {
        "none" => Some(Mode::None),
        "serial" => Some(Mode::Serial),
        "tty" => Some(Mode::Tty),
        "serial+tty" | "tty+serial" => Some(Mode::SerialTty),
        _ => None,
    }
}

pub fn init() {
    let mode = crate::cmdline::CMDLINE
        .split_ascii_whitespace()
        .find_map(|arg| arg.strip_prefix("stdio=").and_then(parse_mode))
        .unwrap_or(Mode::SerialTty);
    MODE.store(mode as u8, Ordering::Relaxed);
}

pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        0 => Mode::None,
        1 => Mode::Serial,
        2 => Mode::Tty,
        _ => Mode::SerialTty,
    }
}

pub fn serial_enabled() -> bool {
    matches!(mode(), Mode::Serial | Mode::SerialTty)
}

pub fn tty_enabled() -> bool {
    matches!(mode(), Mode::Tty | Mode::SerialTty)
}

pub fn write_stdout(buf: &[u8]) {
    console::write_stdout(buf);
}

pub fn write_stderr(buf: &[u8]) {
    console::write_stderr(buf);
}

pub fn read_stdin() -> Option<u8> {
    match mode() {
        Mode::None => None,
        Mode::Serial => read_serial(),
        Mode::Tty => console::INPUT_BUFFER.pop(),
        Mode::SerialTty => console::INPUT_BUFFER.pop().or_else(read_serial),
    }
}

fn read_serial() -> Option<u8> {
    if !uart::SERIAL_OK.load(Ordering::Relaxed) {
        return None;
    }
    let mut res = uart::read();
    if let Some(mut b) = res {
        if b == b'\r' {
            b = b'\n';
            res = Some(b);
        }
        if ECHO_FLAG.load(Ordering::Relaxed) {
            uart::write(b);
            if tty_enabled() {
                console::TERMINAL.lock().process(&[b]);
            }
        }
    }
    res
}

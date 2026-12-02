//! Architecture-neutral terminal input sink.
//!
//! Hardware drivers live under `arch/<arch>/inputdev`; they submit Set-1
//! keyboard scan codes or semantic mouse events through this module.

use core::sync::atomic::Ordering;

use os_terminal::{MouseButton, MouseInput};

use crate::arch::uart;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Move {
        x: isize,
        y: isize,
    },
    Scroll(isize),
    Button {
        button: MouseButtonKind,
        pressed: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButtonKind {
    Left,
    Right,
    Middle,
}

fn submit_echo() {
    let echo = crate::console::ECHO_FLAG.load(Ordering::Relaxed);
    let mut terminal = crate::console::TERMINAL.lock();
    while let Some(byte) = crate::console::ECHO_BUFFER.pop() {
        if echo {
            if crate::stdio::serial_enabled() && uart::SERIAL_OK.load(Ordering::Relaxed) {
                uart::write(byte);
            }
            terminal.process(&[byte]);
        }
        crate::console::INPUT_BUFFER.force_push(byte);
    }
}

/// Submit a Set-1-compatible keyboard make or break scan code.
pub fn submit_keyboard_scancode(scancode: u8) {
    if !crate::stdio::tty_enabled() {
        return;
    }
    let mut terminal = crate::console::TERMINAL.lock();
    terminal.handle_keyboard(scancode);
    drop(terminal);
    submit_echo();
}

/// Submit a source-neutral mouse event to the terminal input sink.
pub fn submit_mouse_event(event: MouseEvent) {
    if !crate::stdio::tty_enabled() {
        return;
    }
    let input = match event {
        MouseEvent::Move { x, y } => MouseInput::Move(x.max(0) as usize, y.max(0) as usize),
        MouseEvent::Scroll(lines) => MouseInput::Scroll(lines),
        MouseEvent::Button { button, pressed } => {
            let button = match button {
                MouseButtonKind::Left => MouseButton::Left,
                MouseButtonKind::Right => MouseButton::Right,
                MouseButtonKind::Middle => MouseButton::Middle,
            };
            if pressed {
                MouseInput::Pressed(button)
            } else {
                MouseInput::Released(button)
            }
        }
    };
    let mut terminal = crate::console::TERMINAL.lock();
    terminal.handle_mouse(input);
    drop(terminal);
    submit_echo();
}

pub fn submit_mouse_scroll(lines: isize) {
    submit_mouse_event(MouseEvent::Scroll(lines));
}

/// Initialise the input backend selected for this target architecture.
pub fn init() {
    crate::arch::inputdev::init();
}

/// Run backend-local input decoding checks.
pub fn test() {
    crate::arch::inputdev::test();
}

/// Poll input only on backends which support polling (currently x86 PS/2).
pub fn poll_once() {
    crate::arch::inputdev::poll_once();
}

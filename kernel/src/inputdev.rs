use core::sync::atomic::{AtomicI16, AtomicU8, Ordering};

use os_terminal::{MouseButton, MouseInput};
use x86_64::instructions::port::{PortReadOnly, PortWriteOnly};

use crate::console::serial;

#[derive(Debug)]
enum Error {
    Timeout,
    TestFailed,
}

/// A source-neutral mouse event understood by the terminal input sink.
///
/// Device drivers should submit semantic events rather than PS/2 packets.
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
    while let Some(b) = crate::console::ECHO_BUFFER.pop() {
        if echo {
            if crate::stdio::serial_enabled() && serial::SERIAL_OK.load(Ordering::Relaxed) {
                serial::write(b);
            }
            terminal.process(&[b]);
        }
        crate::console::INPUT_BUFFER.force_push(b);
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

/// Submit a semantic mouse event to the shared terminal/input sink.
pub fn submit_mouse_event(event: MouseEvent) {
    if !crate::stdio::tty_enabled() {
        return;
    }
    let input = match event {
        MouseEvent::Move { x, y } => {
            crate::virtio_gpu::pointer_motion(x, y);
            MouseInput::Move(x.max(0) as usize, y.max(0) as usize)
        }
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

fn ps2_middle_button(flags: u8) -> bool {
    flags & 0x02 != 0
}

fn ps2_scroll_delta(flags: u8, packet: u8) -> isize {
    packet as i16 as isize - (((flags as i16) << 3) & 0x100) as isize
}

fn is_break_scancode(scancode: u8) -> bool {
    scancode & 0x80 != 0
}

fn wait_write() -> Result<(), Error> {
    let mut port: PortReadOnly<u8> = PortReadOnly::new(0x64);
    unsafe {
        for _ in 0..1000000 {
            if port.read() & 0x02 == 0 {
                return Ok(());
            }
        }
        Err(Error::Timeout)
    }
}

fn wait_read() -> Result<(), Error> {
    let mut port: PortReadOnly<u8> = PortReadOnly::new(0x64);
    unsafe {
        for _ in 0..1000000 {
            if port.read() & 0x01 == 1 {
                return Ok(());
            }
        }
        Err(Error::Timeout)
    }
}

fn read_data() -> Result<u8, Error> {
    wait_read()?;
    unsafe { Ok(PortReadOnly::new(0x60).read()) }
}

fn write_command(cmd: u8) -> Result<(), Error> {
    wait_write()?;
    unsafe {
        PortWriteOnly::new(0x64).write(cmd);
        Ok(())
    }
}

fn write_data(cmd: u8) -> Result<(), Error> {
    wait_write()?;
    unsafe {
        PortWriteOnly::new(0x60).write(cmd);
        Ok(())
    }
}

fn flush_output() {
    let mut port: PortReadOnly<u8> = PortReadOnly::new(0x64);
    for _ in 0..64 {
        unsafe {
            if port.read() & 0x01 == 0 {
                break;
            }
            _ = read_data();
        }
    }
}

fn read_config() -> Result<u8, Error> {
    write_command(0x20)?; // read_config
    read_data()
}

fn write_config(config: u8) -> Result<(), Error> {
    write_command(0x60)?; // write_config
    write_data(config)
}

fn send_to_port1(cmd: u8) -> Result<(), Error> {
    for _ in 0..3 {
        write_data(cmd)?;
        let response = read_data()?;
        if response == 0xfa {
            return Ok(());
        }
        if response != 0xfe {
            return Err(Error::TestFailed);
        }
    }
    Err(Error::Timeout)
}

fn send_to_port2(cmd: u8) -> Result<(), Error> {
    for _ in 0..3 {
        write_command(0xd4)?;
        write_data(cmd)?;
        let response = read_data()?;
        if response == 0xfa {
            return Ok(());
        }
        if response != 0xfe {
            return Err(Error::TestFailed);
        }
    }
    Err(Error::Timeout)
}

pub fn handle_mouse(packet: u8) {
    static CURRENT_PACKET: AtomicU8 = AtomicU8::new(0);
    static FLAGS: AtomicI16 = AtomicI16::new(0);
    static X: AtomicI16 = AtomicI16::new(0);
    // println!(
    //     "debug: handle_mouse() called, CURRENT_PACKET = {}",
    //     CURRENT_PACKET.load(Ordering::Relaxed)
    // );
    match CURRENT_PACKET.load(Ordering::Relaxed) {
        0 => {
            if (packet >> 3) & 1 == 1 {
                // println!("[DEBUG] mouse: raw flags = 0b{:08b}", packet);
                FLAGS.store(packet as i16, Ordering::Relaxed);
                CURRENT_PACKET.store(1, Ordering::Relaxed);
            }
        }
        1 => {
            X.store(
                packet as i16 - ((FLAGS.load(Ordering::Relaxed) << 4) & 0x100),
                Ordering::Relaxed,
            );
            CURRENT_PACKET.store(2, Ordering::Relaxed);
        }
        2 => {
            let flags = FLAGS.load(Ordering::Relaxed);
            let x = X.load(Ordering::Relaxed);
            let y = ps2_scroll_delta(flags as u8, packet);
            // crate::println!(
            //     "[DEBUG] mouse report x: {}, y: {}, middle button: {}, right button: {}, left button: {}",
            //     x, y,
            //     (flags >> 2) & 1,
            //     (flags >> 1) & 1,
            //     flags & 1
            // );
            if ps2_middle_button(flags as u8) {
                submit_mouse_scroll(y);
            } else if flags & 0xc0 == 0 && (x != 0 || y != 0) {
                submit_mouse_event(MouseEvent::Move {
                    x: x as isize,
                    y: -y,
                });
            }
            CURRENT_PACKET.store(0, Ordering::Relaxed);
        }
        _ => unreachable!(),
    }
}

pub fn init() {
    if let Err(e) = init_controller() {
        crate::println!("[WARN] inputdev: PS/2 controller initialization failed ({e:?})");
        return;
    }
    if let Err(e) = init_keyboard() {
        crate::println!("[WARN] inputdev: PS/2 keyboard initialization failed ({e:?})");
    }
    if let Err(e) = init_mouse() {
        crate::println!("[WARN] inputdev: PS/2 mouse initialization failed ({e:?})");
    }
}

fn init_controller() -> Result<(), Error> {
    write_command(0xad)?; // disable_port1
    write_command(0xa7)?; // disable_port2
    flush_output();
    let config = read_config()? & 0b11111100u8;
    write_config(config)?;
    write_command(0xaa)?; // test_controller
    let response = read_data()?;
    if response != 0x55 {
        return Err(Error::TestFailed);
    }
    write_config(config)?;
    write_command(0xa8)?; // enable_port2
    let config2 = read_config()?;
    if config2 & 0x20 != 0 {
        return Err(Error::TestFailed);
    }
    write_command(0xa7)?; // disable_port2
    write_command(0xab)?; // test_port1
    let response2 = read_data()?;
    if response2 != 0 {
        return Err(Error::TestFailed);
    }
    write_command(0xa9)?; // test_port2
    let response3 = read_data()?;
    if response3 != 0 {
        return Err(Error::TestFailed);
    }
    Ok(())
}

fn init_keyboard() -> Result<(), Error> {
    write_command(0xae)?; // enable_port1
    flush_output();
    send_to_port1(0xff)?; // dev_reset
    let response = read_data()?;
    if response != 0xaa {
        return Err(Error::TestFailed);
    }
    send_to_port1(0xf4)?; // dev_enable
    let mut config = read_config()?;
    config |= 1;
    config &= 0b11101111;
    write_config(config)?;
    Ok(())
}

fn init_mouse() -> Result<(), Error> {
    write_command(0xa8)?; // enable_port2
    flush_output();
    send_to_port2(0xff)?; // dev_reset
    let response = read_data()?;
    if response != 0xaa {
        return Err(Error::TestFailed);
    }
    let data = read_data()?;
    if data != 0 {
        return Err(Error::TestFailed);
    }
    send_to_port2(0xf4)?; // dev_enable
    send_to_port2(0xf3)?; // set_sample_rate
    send_to_port2(10)?;
    let mut config = read_config()?;
    config |= 0b00000011;
    config &= 0b11001111;
    write_config(config)?;
    Ok(())
}

fn handle_status_data(status: u8, data: u8) {
    if status & 0x20 == 0x20 {
        handle_mouse(data);
    } else {
        let scancode = data;
        submit_keyboard_scancode(scancode);
    }
}

pub fn interrupt_handler() {
    unsafe {
        loop {
            let status: u8 = PortReadOnly::new(0x64).read();
            if status & 1 == 0 {
                break;
            }
            let data: u8 = PortReadOnly::new(0x60).read();
            handle_status_data(status, data);
        }
    }
}

pub fn poll_once() {
    let mut status_port = PortReadOnly::<u8>::new(0x64);
    let mut data_port = PortReadOnly::<u8>::new(0x60);
    unsafe {
        let status = status_port.read();
        if status & 1 == 1 {
            let data = data_port.read();
            handle_status_data(status, data);
        }
    }
}

/// Run input decoding self-tests without relying on the Rust test harness.
pub fn test() {
    assert!(!is_break_scancode(0x1e));
    assert!(is_break_scancode(0x9e));
    assert_eq!(ps2_scroll_delta(0x00, 5), 5);
    assert_eq!(ps2_scroll_delta(0x20, 0xfb), -5);
    assert!(!ps2_middle_button(0x01));
    assert!(ps2_middle_button(0x02));
    crate::println!("[INFO] inputdev: source-neutral input self-tests passed");
}

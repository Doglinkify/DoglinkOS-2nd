//! Virtio-mmio input backend for RISC-V virtual machines.
//!
//! Limine supplies the platform DTB.  We discover `virtio,mmio` nodes, bind
//! only devices reporting virtio device ID 18 (`VIRTIO_ID_INPUT`), and receive
//! keyboard EV_KEY events through a single virtqueue.

use alloc::boxed::Box;
use core::mem::size_of;
use core::ptr::{read_volatile, write_volatile};

use spin::Mutex;

const VIRTIO_MMIO_MAGIC_VALUE: usize = 0x000;
const VIRTIO_MMIO_VERSION: usize = 0x004;
const VIRTIO_MMIO_DEVICE_ID: usize = 0x008;
const VIRTIO_MMIO_DEVICE_FEATURES: usize = 0x010;
const VIRTIO_MMIO_DEVICE_FEATURES_SEL: usize = 0x014;
const VIRTIO_MMIO_DRIVER_FEATURES: usize = 0x020;
const VIRTIO_MMIO_DRIVER_FEATURES_SEL: usize = 0x024;
const VIRTIO_MMIO_QUEUE_SEL: usize = 0x030;
const VIRTIO_MMIO_QUEUE_NUM_MAX: usize = 0x034;
const VIRTIO_MMIO_QUEUE_NUM: usize = 0x038;
const VIRTIO_MMIO_QUEUE_READY: usize = 0x044;
const VIRTIO_MMIO_QUEUE_NOTIFY: usize = 0x050;
const VIRTIO_MMIO_INTERRUPT_STATUS: usize = 0x060;
const VIRTIO_MMIO_INTERRUPT_ACK: usize = 0x064;
const VIRTIO_MMIO_STATUS: usize = 0x070;
const VIRTIO_MMIO_QUEUE_DESC_LOW: usize = 0x080;
const VIRTIO_MMIO_QUEUE_DESC_HIGH: usize = 0x084;
const VIRTIO_MMIO_QUEUE_DRIVER_LOW: usize = 0x090;
const VIRTIO_MMIO_QUEUE_DRIVER_HIGH: usize = 0x094;
const VIRTIO_MMIO_QUEUE_DEVICE_LOW: usize = 0x0a0;
const VIRTIO_MMIO_QUEUE_DEVICE_HIGH: usize = 0x0a4;

const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976;
const VIRTIO_VERSION_2: u32 = 2;
const VIRTIO_ID_INPUT: u32 = 18;
const VIRTIO_STATUS_ACKNOWLEDGE: u32 = 1;
const VIRTIO_STATUS_DRIVER: u32 = 2;
const VIRTIO_STATUS_DRIVER_OK: u32 = 4;
const VIRTIO_F_VERSION_1: u32 = 1;
const VIRTIO_STATUS_FEATURES_OK: u32 = 8;
const VIRTQ_DESC_F_WRITE: u16 = 2;
const QUEUE_SIZE: u16 = 16;
const EV_KEY: u16 = 1;

static KEYBOARD: Mutex<Option<VirtioKeyboard>> = Mutex::new(None);

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtqDesc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtqAvail {
    flags: u16,
    idx: u16,
    ring: [u16; QUEUE_SIZE as usize],
    used_event: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtqUsedElem {
    id: u32,
    len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtqUsed {
    flags: u16,
    idx: u16,
    ring: [VirtqUsedElem; QUEUE_SIZE as usize],
    avail_event: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    event_type: u16,
    code: u16,
    value: i32,
}

#[repr(C, align(4096))]
struct QueueMemory {
    desc: [VirtqDesc; QUEUE_SIZE as usize],
    avail: VirtqAvail,
    used: VirtqUsed,
    events: [InputEvent; QUEUE_SIZE as usize],
}

impl QueueMemory {
    const EMPTY_DESC: VirtqDesc = VirtqDesc {
        addr: 0,
        len: 0,
        flags: 0,
        next: 0,
    };
    const EMPTY_EVENT: InputEvent = InputEvent {
        event_type: 0,
        code: 0,
        value: 0,
    };

    fn new() -> Self {
        Self {
            desc: [Self::EMPTY_DESC; QUEUE_SIZE as usize],
            avail: VirtqAvail {
                flags: 0,
                idx: 0,
                ring: [0; QUEUE_SIZE as usize],
                used_event: 0,
            },
            used: VirtqUsed {
                flags: 0,
                idx: 0,
                ring: [VirtqUsedElem { id: 0, len: 0 }; QUEUE_SIZE as usize],
                avail_event: 0,
            },
            events: [Self::EMPTY_EVENT; QUEUE_SIZE as usize],
        }
    }
}

struct VirtioKeyboard {
    base: usize,

    queue: &'static mut QueueMemory,
    used_idx: u16,
}

pub fn init() {
    let fdt = crate::arch::riscv64::dtb::get();
    let mut count = 0;
    for node in fdt.all_nodes().filter(|node| {
        node.compatible()
            .is_some_and(|compatible| compatible.all().any(|value| value == "virtio,mmio"))
    }) {
        let Some(region) = node.reg().and_then(|mut regions| regions.next()) else {
            continue;
        };
        let Some(irq) = node
            .property("interrupts")
            .and_then(|property| read_cell(property.value, 0))
        else {
            continue;
        };
        let base = crate::mm::phys_to_virt(region.starting_address as usize as u64) as usize;
        if let Some(device) = VirtioKeyboard::new(base) {
            crate::arch::platform_interrupts::register_handler(irq, interrupt_handler);
            *KEYBOARD.lock() = Some(device);
            count += 1;
        }
    }
    if count == 0 {
        crate::println!("[INFO] inputdev: no virtio-mmio keyboard found in DTB");
    }
}

impl VirtioKeyboard {
    fn new(base: usize) -> Option<Self> {
        unsafe {
            if read32(base, VIRTIO_MMIO_MAGIC_VALUE) != VIRTIO_MMIO_MAGIC
                || read32(base, VIRTIO_MMIO_VERSION) != VIRTIO_VERSION_2
                || read32(base, VIRTIO_MMIO_DEVICE_ID) != VIRTIO_ID_INPUT
            {
                return None;
            }
            write32(base, VIRTIO_MMIO_STATUS, 0);
            write32(
                base,
                VIRTIO_MMIO_STATUS,
                VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER,
            );
            // Virtio-mmio version 2 requires VIRTIO_F_VERSION_1 (feature bit 32).
            write32(base, VIRTIO_MMIO_DEVICE_FEATURES_SEL, 1);
            if read32(base, VIRTIO_MMIO_DEVICE_FEATURES) & VIRTIO_F_VERSION_1 == 0 {
                return None;
            }
            write32(base, VIRTIO_MMIO_DRIVER_FEATURES_SEL, 0);
            write32(base, VIRTIO_MMIO_DRIVER_FEATURES, 0);
            write32(base, VIRTIO_MMIO_DRIVER_FEATURES_SEL, 1);
            write32(base, VIRTIO_MMIO_DRIVER_FEATURES, VIRTIO_F_VERSION_1);
            write32(
                base,
                VIRTIO_MMIO_STATUS,
                VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER | VIRTIO_STATUS_FEATURES_OK,
            );
            if read32(base, VIRTIO_MMIO_STATUS) & VIRTIO_STATUS_FEATURES_OK == 0 {
                return None;
            }

            write32(base, VIRTIO_MMIO_QUEUE_SEL, 0);
            if read32(base, VIRTIO_MMIO_QUEUE_NUM_MAX) < QUEUE_SIZE as u32 {
                return None;
            }
            let queue = Box::leak(Box::new(QueueMemory::new()));
            for index in 0..QUEUE_SIZE as usize {
                queue.desc[index] = VirtqDesc {
                    addr: virt_to_phys(&queue.events[index] as *const InputEvent as usize),
                    len: size_of::<InputEvent>() as u32,
                    flags: VIRTQ_DESC_F_WRITE,
                    next: 0,
                };
                queue.avail.ring[index] = index as u16;
            }
            queue.avail.idx = QUEUE_SIZE;
            core::sync::atomic::fence(core::sync::atomic::Ordering::Release);

            write32(base, VIRTIO_MMIO_QUEUE_NUM, QUEUE_SIZE as u32);
            let desc = virt_to_phys(queue.desc.as_ptr() as usize);
            let avail = virt_to_phys(&queue.avail as *const _ as usize);
            let used = virt_to_phys(&queue.used as *const _ as usize);
            write32(base, VIRTIO_MMIO_QUEUE_DESC_LOW, desc as u32);
            write32(base, VIRTIO_MMIO_QUEUE_DESC_HIGH, (desc >> 32) as u32);
            write32(base, VIRTIO_MMIO_QUEUE_DRIVER_LOW, avail as u32);
            write32(base, VIRTIO_MMIO_QUEUE_DRIVER_HIGH, (avail >> 32) as u32);
            write32(base, VIRTIO_MMIO_QUEUE_DEVICE_LOW, used as u32);
            write32(base, VIRTIO_MMIO_QUEUE_DEVICE_HIGH, (used >> 32) as u32);
            write32(base, VIRTIO_MMIO_QUEUE_READY, 1);
            write32(base, VIRTIO_MMIO_QUEUE_NOTIFY, 0);
            write32(
                base,
                VIRTIO_MMIO_STATUS,
                VIRTIO_STATUS_ACKNOWLEDGE
                    | VIRTIO_STATUS_DRIVER
                    | VIRTIO_STATUS_FEATURES_OK
                    | VIRTIO_STATUS_DRIVER_OK,
            );
            Some(Self {
                base,
                queue,
                used_idx: 0,
            })
        }
    }

    fn handle_interrupt(&mut self) {
        let status = unsafe { read32(self.base, VIRTIO_MMIO_INTERRUPT_STATUS) };
        unsafe { write32(self.base, VIRTIO_MMIO_INTERRUPT_ACK, status) };
        core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
        while self.used_idx != self.queue.used.idx {
            let used = self.queue.used.ring[(self.used_idx as usize) % QUEUE_SIZE as usize];
            self.used_idx = self.used_idx.wrapping_add(1);
            let index = used.id as usize;
            if index >= QUEUE_SIZE as usize || used.len < size_of::<InputEvent>() as u32 {
                continue;
            }
            let event = self.queue.events[index];
            if event.event_type == EV_KEY {
                submit_ev_key(event.code, event.value);
            }
            self.queue.avail.ring[(self.queue.avail.idx as usize) % QUEUE_SIZE as usize] =
                index as u16;
            core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
            self.queue.avail.idx = self.queue.avail.idx.wrapping_add(1);
        }
        unsafe { write32(self.base, VIRTIO_MMIO_QUEUE_NOTIFY, 0) };
    }
}

fn interrupt_handler() {
    if let Some(keyboard) = KEYBOARD.lock().as_mut() {
        keyboard.handle_interrupt();
    }
}

fn submit_ev_key(code: u16, value: i32) {
    let Some(scancode) = linux_key_to_set1(code) else {
        return;
    };
    match value {
        0 => crate::inputdev::submit_keyboard_scancode(scancode | 0x80),
        1 | 2 => crate::inputdev::submit_keyboard_scancode(scancode),
        _ => {}
    }
}

fn linux_key_to_set1(code: u16) -> Option<u8> {
    Some(match code {
        1 => 0x01,
        2..=10 => (code - 2) as u8 + 0x02,
        11 => 0x0b,
        12 => 0x0c,
        14 => 0x0e,
        15 => 0x0f,
        16..=25 => {
            [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19][(code - 16) as usize]
        }
        28 => 0x1c,
        29 => 0x1d,
        30..=38 => [0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26][(code - 30) as usize],
        39 => 0x27,
        40 => 0x28,
        41 => 0x29,
        42 => 0x2a,
        43 => 0x2b,
        44..=50 => [0x2c, 0x2d, 0x2e, 0x2f, 0x30, 0x31, 0x32][(code - 44) as usize],
        51 => 0x33,
        52 => 0x34,
        53 => 0x35,
        54 => 0x36,
        56 => 0x38,
        57 => 0x39,
        58 => 0x3a,
        _ => return None,
    })
}

fn virt_to_phys(address: usize) -> u64 {
    address as u64 - crate::mm::phys_to_virt(0)
}

unsafe fn read32(base: usize, offset: usize) -> u32 {
    unsafe { read_volatile((base + offset) as *const u32) }
}

unsafe fn write32(base: usize, offset: usize, value: u32) {
    unsafe { write_volatile((base + offset) as *mut u32, value) }
}

fn read_cell(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

pub fn poll_once() {}

pub fn test() {
    assert_eq!(linux_key_to_set1(30), Some(0x1e));
    assert_eq!(linux_key_to_set1(28), Some(0x1c));
}

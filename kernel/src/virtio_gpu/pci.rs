use core::ptr::{copy_nonoverlapping, read_volatile, write_bytes, write_volatile};
use core::sync::atomic::{Ordering, fence};

use crate::mm::dma::{DmaBuffer, MmioMapping};
use crate::mm::page_alloc::PAGE_SIZE;
use crate::pcie::enumrate::PCIConfigSpace;

use super::Error;

const COMMON: u8 = 1;
const NOTIFY: u8 = 2;
const DEVICE: u8 = 4;
const SHARED_MEMORY: u8 = 8;
const GPU_HOST_VISIBLE: u8 = 1;
const VENDOR_CAP: u8 = 9;
const MEM_ENABLE: u16 = 1 << 1;
const BUS_MASTER: u16 = 1 << 2;
const INTX_DISABLE: u16 = 1 << 10;
const VERSION_1_HIGH: u32 = 1;
const ACK_DRIVER: u8 = 1 | 2;
const DRIVER_OK: u8 = 4;
const FEATURES_OK: u8 = 8;
const NEEDS_RESET: u8 = 64;
const POLL_LIMIT: usize = 2_000_000;
const SLOW_POLL_LIMIT: usize = 40_000_000;

pub(super) const HEADER: usize = 24;
const QUEUE_SIZE: u16 = 2;
const AVAIL: usize = 16 * QUEUE_SIZE as usize;
const USED: usize = 48;
const REQUEST: usize = 64 + 16;
const RESPONSE: usize = PAGE_SIZE;
const DMA_SIZE: usize = 2 * PAGE_SIZE;

pub(super) struct Pci {
    common: Registers,
    notify: MmioRange,
    device: Registers,
    host_visible: Option<MmioRange>,
    notify_multiplier: u32,
}

impl Pci {
    pub fn discover(cfg: &PCIConfigSpace) -> Result<Self, Error> {
        let mut common = None;
        let mut notify = None;
        let mut device = None;
        let mut host_visible = None;
        for cap in cfg.capabilities().filter(|cap| cap.id == VENDOR_CAP) {
            let at = cap.offset as usize;
            let size = cfg.read_u8(at + 2) as usize;
            if size < 16 || at + size > 256 {
                continue;
            }
            let kind = cfg.read_u8(at + 3);
            let mut region = Region {
                bar: cfg.read_u8(at + 4),
                offset: u64::from(cfg.read_u32(at + 8)),
                len: u64::from(cfg.read_u32(at + 12)),
            };
            match kind {
                COMMON if common.is_none() && region.len >= 56 => common = Some(region),
                NOTIFY if notify.is_none() && size >= 20 && region.len >= 2 => {
                    notify = Some((region, cfg.read_u32(at + 16)));
                }
                DEVICE if device.is_none() && region.len >= 16 => device = Some(region),
                SHARED_MEMORY if size >= 24 && cfg.read_u8(at + 5) == GPU_HOST_VISIBLE => {
                    region.offset |= u64::from(cfg.read_u32(at + 16)) << 32;
                    region.len |= u64::from(cfg.read_u32(at + 20)) << 32;
                    if region.len != 0
                        && region.offset % PAGE_SIZE as u64 == 0
                        && region.len % PAGE_SIZE as u64 == 0
                    {
                        host_visible = Some(region);
                    }
                }
                _ => {}
            }
        }
        let (common, (notify, notify_multiplier), device) = (
            common.ok_or(Error::Capabilities)?,
            notify.ok_or(Error::Capabilities)?,
            device.ok_or(Error::Capabilities)?,
        );
        let bars = probe_bars(
            cfg,
            &[Some(common), Some(notify), Some(device), host_visible],
        );
        let common = common.range(&bars)?.map(0, 56, 4)?;
        let notify = notify.range(&bars)?;
        let device = device.range(&bars)?.map(0, 16, 4)?;
        let host_visible = host_visible.and_then(|r| r.range(&bars).ok());
        unsafe { cfg.update_command(MEM_ENABLE | BUS_MASTER | INTX_DISABLE, 0) };
        Ok(Self {
            common,
            notify,
            device,
            host_visible,
            notify_multiplier,
        })
    }

    pub fn host_visible_size(&self) -> u64 {
        self.host_visible.as_ref().map_or(0, |range| range.len)
    }

    pub fn map_host_visible(&self, offset: u64, len: usize) -> Result<MmioMapping, Error> {
        let window = self.host_visible.as_ref().ok_or(Error::Capabilities)?;
        window.map(offset, len, PAGE_SIZE as u64).map(|map| map.0)
    }

    pub fn reset(&self) -> bool {
        self.common.write8(20, 0);
        wait(POLL_LIMIT, || self.common.read8(20) == 0)
    }

    pub fn negotiate(&self, supported: u32) -> Result<u32, Error> {
        if !self.reset() {
            return Err(Error::Timeout);
        }
        self.common.write8(20, 1);
        self.common.write8(20, ACK_DRIVER);
        self.common.write32(0, 0);
        let features = self.common.read32(4) & supported;
        self.common.write32(0, 1);
        if self.common.read32(4) & VERSION_1_HIGH == 0 {
            return Err(Error::Features);
        }
        self.common.write32(8, 0);
        self.common.write32(12, features);
        self.common.write32(8, 1);
        self.common.write32(12, VERSION_1_HIGH);
        self.common.write8(20, ACK_DRIVER | FEATURES_OK);
        if self.common.read8(20) & FEATURES_OK == 0 {
            return Err(Error::Features);
        }
        self.common.write16(16, u16::MAX);
        Ok(features)
    }

    pub fn queue(&self, index: u16) -> Result<Queue, Error> {
        if index >= self.common.read16(18) {
            return Err(Error::Queue);
        }
        self.common.write16(22, index);
        if self.common.read16(24) < QUEUE_SIZE || self.common.read16(28) != 0 {
            return Err(Error::Queue);
        }
        let notify_offset = u64::from(self.common.read16(30)) * u64::from(self.notify_multiplier);
        let notify = self.notify.map(notify_offset, 2, 2)?;
        let dma = DmaBuffer::new(DMA_SIZE, PAGE_SIZE).map_err(|_| Error::Dma)?;
        let addr = dma.physical_address();
        // The split queue is polled; disable used-buffer interrupts until a handler is installed.
        unsafe { write_volatile(dma.as_ptr().add(AVAIL).cast::<u16>(), 1) };
        self.common.write16(24, QUEUE_SIZE);
        self.common.write16(26, u16::MAX);
        self.common.write_address(32, addr);
        self.common.write_address(40, addr + AVAIL as u64);
        self.common.write_address(48, addr + USED as u64);
        self.common.write16(28, 1);
        Ok(Queue {
            dma,
            notify,
            index,
            submitted: 0,
            pending: false,
        })
    }

    pub fn start(&self) -> Result<(), Error> {
        self.common.write8(20, ACK_DRIVER | FEATURES_OK | DRIVER_OK);
        self.check_status()
    }

    fn check_status(&self) -> Result<(), Error> {
        if self.common.read8(20) & (DRIVER_OK | NEEDS_RESET) != DRIVER_OK {
            return Err(Error::Queue);
        }
        Ok(())
    }

    pub fn scanout_count(&self) -> Result<usize, Error> {
        for _ in 0..16 {
            let generation = self.common.read8(21);
            let count = self.device.read32(8);
            if generation == self.common.read8(21) {
                return Ok(count as usize);
            }
        }
        Err(Error::Display)
    }

    pub fn capset_count(&self) -> u32 {
        self.device.read32(12)
    }

    pub fn take_display_event(&self) -> bool {
        if self.device.read32(0) & 1 != 0 {
            self.device.write32(4, 1);
            true
        } else {
            false
        }
    }
}

pub(super) struct Queue {
    dma: DmaBuffer,
    notify: Registers,
    index: u16,
    submitted: u16,
    pending: bool,
}

impl Queue {
    pub fn transact(
        &mut self,
        pci: &Pci,
        opcode: u32,
        payload: &[u8],
        capacity: usize,
        fence_id: u64,
        context: u32,
        ring: Option<u8>,
    ) -> Result<&[u8], Error> {
        pci.check_status()?;
        if self.pending
            || payload.len() > RESPONSE - REQUEST - HEADER
            || capacity > DMA_SIZE - RESPONSE
        {
            return Err(Error::Queue);
        }
        let base = self.dma.as_ptr();
        let addr = self.dma.physical_address();
        let slot = (self.submitted % QUEUE_SIZE) as usize;
        self.submitted = self.submitted.wrapping_add(1);
        self.pending = true;
        unsafe {
            let request = base.add(REQUEST);
            write_bytes(request, 0, HEADER);
            write_volatile(request.cast::<u32>(), opcode);
            write_volatile(request.add(16).cast::<u32>(), context);
            if fence_id != 0 {
                write_volatile(
                    request.add(4).cast::<u32>(),
                    if ring.is_some() { 3 } else { 1 },
                );
                write_volatile(request.add(8).cast::<u64>(), fence_id);
                if let Some(ring) = ring {
                    write_volatile(request.add(20), ring);
                }
            }
            copy_nonoverlapping(payload.as_ptr(), request.add(HEADER), payload.len());
            write_desc(
                base,
                addr + REQUEST as u64,
                (HEADER + payload.len()) as u32,
                u16::from(capacity != 0),
                1,
            );
            if capacity != 0 {
                write_desc(base.add(16), addr + RESPONSE as u64, capacity as u32, 2, 0);
            }
            write_volatile(base.add(AVAIL + 4 + slot * 2).cast::<u16>(), 0);
            fence(Ordering::Release);
            write_volatile(base.add(AVAIL + 2).cast::<u16>(), self.submitted);
        }
        fence(Ordering::SeqCst);
        self.notify.write16(0, self.index);
        let used = unsafe { base.add(USED + 2).cast::<u16>() };
        // A host driver may initialize Vulkan here, and QEMU unmaps blobs after an RCU grace period.
        let limit = if ring.is_some() || opcode == super::venus::UNMAP_BLOB {
            SLOW_POLL_LIMIT
        } else {
            POLL_LIMIT
        };
        if !wait(limit, || unsafe { read_volatile(used) == self.submitted }) {
            return Err(Error::Timeout);
        }
        fence(Ordering::Acquire);
        let (id, len) = unsafe {
            let elem = base.add(USED + 4 + slot * 8).cast::<u32>();
            (read_volatile(elem), read_volatile(elem.add(1)) as usize)
        };
        self.pending = false;
        if id != 0 || len > capacity || (capacity != 0 && len < HEADER) {
            return Err(Error::Queue);
        }
        // The used entry hands the response back to the CPU until the next submission.
        Ok(unsafe { core::slice::from_raw_parts(base.add(RESPONSE), len) })
    }
}

unsafe fn write_desc(base: *mut u8, addr: u64, len: u32, flags: u16, next: u16) {
    unsafe {
        write_volatile(base.cast::<u64>(), addr);
        write_volatile(base.add(8).cast::<u32>(), len);
        write_volatile(base.add(12).cast::<u16>(), flags);
        write_volatile(base.add(14).cast::<u16>(), next);
    }
}

fn wait(limit: usize, mut ready: impl FnMut() -> bool) -> bool {
    for _ in 0..limit {
        if ready() {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

struct Registers(MmioMapping);

impl Registers {
    fn read8(&self, at: usize) -> u8 {
        unsafe { read_volatile(self.0.as_ptr().add(at)) }
    }
    fn read16(&self, at: usize) -> u16 {
        unsafe { read_volatile(self.0.as_ptr().add(at).cast()) }
    }
    fn read32(&self, at: usize) -> u32 {
        unsafe { read_volatile(self.0.as_ptr().add(at).cast()) }
    }
    fn write8(&self, at: usize, value: u8) {
        unsafe { write_volatile(self.0.as_ptr().add(at), value) }
    }
    fn write16(&self, at: usize, value: u16) {
        unsafe { write_volatile(self.0.as_ptr().add(at).cast(), value) }
    }
    fn write32(&self, at: usize, value: u32) {
        unsafe { write_volatile(self.0.as_ptr().add(at).cast(), value) }
    }
    fn write_address(&self, at: usize, value: u64) {
        self.write32(at, value as u32);
        self.write32(at + 4, (value >> 32) as u32);
    }
}

#[derive(Clone, Copy)]
struct Region {
    bar: u8,
    offset: u64,
    len: u64,
}

type Bar = Option<(u64, u64)>;

impl Region {
    fn range(self, bars: &[Bar; 6]) -> Result<MmioRange, Error> {
        let (base, size) = bars
            .get(self.bar as usize)
            .copied()
            .flatten()
            .ok_or(Error::Capabilities)?;
        if self
            .offset
            .checked_add(self.len)
            .is_none_or(|end| end > size)
        {
            return Err(Error::Capabilities);
        }
        let addr = base.checked_add(self.offset).ok_or(Error::Capabilities)?;
        if addr.checked_add(self.len).is_none_or(|end| end > 1 << 52) {
            return Err(Error::Capabilities);
        }
        Ok(MmioRange {
            base: addr,
            len: self.len,
        })
    }
}

struct MmioRange {
    base: u64,
    len: u64,
}

impl MmioRange {
    fn map(&self, offset: u64, len: usize, align: u64) -> Result<Registers, Error> {
        if len == 0
            || offset
                .checked_add(len as u64)
                .is_none_or(|end| end > self.len)
        {
            return Err(Error::Capabilities);
        }
        let addr = self.base + offset;
        let direct_map = crate::mm::phys_to_virt(0);
        if addr % align != 0
            || [addr, addr + len as u64 - 1].into_iter().any(|physical| {
                physical
                    .checked_add(direct_map)
                    .is_none_or(|virt| x86_64::VirtAddr::try_new(virt).is_err())
            })
        {
            return Err(Error::Capabilities);
        }
        unsafe { MmioMapping::map(addr, len) }
            .map(Registers)
            .map_err(|_| Error::Mmio)
    }
}

fn probe_bars(cfg: &PCIConfigSpace, needed: &[Option<Region>]) -> [Bar; 6] {
    let mut bars = [None; 6];
    if cfg.read_u8(0x0e) & 0x7f != 0 {
        return bars;
    }
    let command = cfg.command();
    // BAR sizing is done before the driver owns any queues and with address decoding disabled.
    unsafe { cfg.write_u16(4, command & !(MEM_ENABLE | BUS_MASTER)) };
    let mut bar = 0;
    while bar < bars.len() {
        let at = 0x10 + bar * 4;
        let low = cfg.read_u32(at);
        let wide = low & 7 == 4;
        let valid = low & 7 == 0 || (wide && bar + 1 < bars.len());
        if valid
            && needed
                .iter()
                .flatten()
                .any(|region| region.bar as usize == bar)
        {
            let high = if wide { cfg.read_u32(at + 4) } else { 0 };
            let mask = unsafe {
                cfg.write_u32(at, u32::MAX);
                if wide {
                    cfg.write_u32(at + 4, u32::MAX);
                }
                let mask_low = cfg.read_u32(at) & !15;
                let mask_high = if wide { cfg.read_u32(at + 4) } else { u32::MAX };
                cfg.write_u32(at, low);
                if wide {
                    cfg.write_u32(at + 4, high);
                }
                (u64::from(mask_high) << 32) | u64::from(mask_low)
            };
            let size = (!mask).wrapping_add(1);
            let base = (u64::from(high) << 32) | u64::from(low & !15);
            if base != 0
                && size.is_power_of_two()
                && base % size == 0
                && base.checked_add(size).is_some()
            {
                bars[bar] = Some((base, size));
            }
        }
        bar += if wide { 2 } else { 1 };
    }
    unsafe { cfg.write_u16(4, command) };
    bars
}

pub mod abi;
mod pci;
mod venus;
mod venus_user;
mod virgl;
pub use venus::VenusInfo;
pub(crate) mod virgl_user;

use core::sync::atomic::{AtomicIsize, Ordering};
use spin::{Mutex, Once};

use crate::console::FrameBuffer;
use crate::mm::dma::DmaBuffer;
use crate::mm::page_alloc::PAGE_SIZE;
use crate::pcie::enumrate::{PCIConfigSpace, doit};

use pci::{HEADER, Pci, Queue};

const VIRTIO_GPU_PCI_ID: u32 = 0x1050_1af4;
const FEATURE_EDID: u32 = 1 << 1;
const MAX_SCANOUTS: usize = 16;
const DISPLAY_INFO_LEN: usize = HEADER + MAX_SCANOUTS * 24;
const EDID_OFFSET: usize = HEADER + 8;
const EDID_MAX: usize = 1024;
const MAX_DIMENSION: u32 = 4096;
const DEFAULT_MODE: (u32, u32) = (1024, 768);
const PRESENT_TICKS: usize = 4;

const GET_DISPLAY_INFO: u32 = 0x0100;
const RESOURCE_CREATE_2D: u32 = 0x0101;
const SET_SCANOUT: u32 = 0x0103;
const RESOURCE_FLUSH: u32 = 0x0104;
const TRANSFER_TO_HOST_2D: u32 = 0x0105;
const RESOURCE_ATTACH_BACKING: u32 = 0x0106;
const GET_EDID: u32 = 0x010a;
const UPDATE_CURSOR: u32 = 0x0300;
const MOVE_CURSOR: u32 = 0x0301;
const OK_NODATA: u32 = 0x1100;
const OK_DISPLAY_INFO: u32 = 0x1101;
const OK_EDID: u32 = 0x1104;
const B8G8R8A8: u32 = 1;
const B8G8R8X8: u32 = 2;
const DESKTOP: u32 = 1;
const CURSOR: u32 = 2;
const CURSOR_SIZE: u32 = 64;

static GPU: Mutex<Option<Gpu>> = Mutex::new(None);
static FRAMEBUFFER: Once<FrameBuffer> = Once::new();
static POINTER_X: AtomicIsize = AtomicIsize::new(0);
static POINTER_Y: AtomicIsize = AtomicIsize::new(0);

#[derive(Debug)]
pub enum Error {
    Capabilities,
    Mmio,
    Features,
    Queue,
    Timeout,
    Dma,
    Display,
    Virgl,
    Venus(&'static str),
    VenusVk { command: u32, code: i32 },
    Response { command: u32, code: u32 },
}

pub struct InitInfo {
    pub width: u32,
    pub height: u32,
    pub scanouts: u32,
    pub edid: u32,
    pub virgl: Option<(u32, u32)>,
    pub venus: Option<Result<VenusInfo, Error>>,
}

struct Gpu {
    pub(super) pci: Pci,
    control: Option<Queue>,
    cursor: Option<Queue>,
    desktop: Option<DmaBuffer>,
    cursor_image: Option<DmaBuffer>,
    virgl_backing: Option<DmaBuffer>,
    virgl: Option<(u32, u32)>,
    virgl_clients: virgl_user::Worker,
    venus_present_owner: Option<u32>,
    width: u32,
    height: u32,
    features: u32,
    next_fence: u64,
    active: u16,
    edid: u16,
    pointer: (u32, u32),
    pointer_output: Option<u32>,
    cursor_ready: bool,
    last_present: usize,
    failed: bool,
}

// The GPU is owned by the boot/idle CPU; the DMA pages remain pinned for the lifetime of its framebuffer ABI.
unsafe impl Send for Gpu {}

impl Gpu {
    fn start(config: &PCIConfigSpace) -> Result<Self, Error> {
        let pci = Pci::discover(config)?;
        let mut gpu = Self {
            pci,
            control: None,
            cursor: None,
            desktop: None,
            cursor_image: None,
            virgl_backing: None,
            virgl: None,
            virgl_clients: virgl_user::Worker::default(),
            venus_present_owner: None,
            width: 0,
            height: 0,
            features: 0,
            next_fence: 1,
            active: 0,
            edid: 0,
            pointer: (0, 0),
            pointer_output: None,
            cursor_ready: false,
            last_present: 0,
            failed: false,
        };
        let mut features = FEATURE_EDID | virgl::FEATURE;
        if gpu.pci.host_visible_size() >= PAGE_SIZE as u64 {
            features |= venus::FEATURES;
        }
        gpu.features = gpu.pci.negotiate(features)?;
        gpu.control = Some(gpu.pci.queue(0)?);
        gpu.cursor = Some(gpu.pci.queue(1)?);
        gpu.pci.start()?;
        if gpu.features & virgl::FEATURE != 0 {
            gpu.virgl = Some(gpu.virgl_selftest()?);
        }
        gpu.pci.take_display_event();
        let (enabled, requested) = gpu.displays()?;
        (gpu.width, gpu.height) = requested.unwrap_or(DEFAULT_MODE);
        let pixels = match alloc_pixels(gpu.width, gpu.height) {
            Ok(pixels) => pixels,
            Err(_) if (gpu.width, gpu.height) != DEFAULT_MODE => {
                (gpu.width, gpu.height) = DEFAULT_MODE;
                alloc_pixels(gpu.width, gpu.height)?
            }
            Err(error) => return Err(error),
        };
        let address = pixels.physical_address();
        gpu.desktop = Some(pixels);
        gpu.cursor_image = Some(alloc_pixels(CURSOR_SIZE, CURSOR_SIZE)?);
        gpu.create_resource(DESKTOP, B8G8R8X8, gpu.width, gpu.height, address)?;
        gpu.bind_outputs(enabled)?;
        gpu.pointer = (gpu.width / 2, gpu.height / 2);
        gpu.present()?;
        Ok(gpu)
    }

    fn control(
        &mut self,
        opcode: u32,
        payload: &[u8],
        capacity: usize,
        expected: u32,
    ) -> Result<&[u8], Error> {
        self.control_in_context(0, opcode, payload, capacity, expected)
    }

    fn control_in_context(
        &mut self,
        context: u32,
        opcode: u32,
        payload: &[u8],
        capacity: usize,
        expected: u32,
    ) -> Result<&[u8], Error> {
        self.control_with_ring(context, None, opcode, payload, capacity, expected)
    }

    pub(super) fn control_with_ring(
        &mut self,
        context: u32,
        ring: Option<u8>,
        opcode: u32,
        payload: &[u8],
        capacity: usize,
        expected: u32,
    ) -> Result<&[u8], Error> {
        let fence = self.next_fence;
        self.next_fence = fence.wrapping_add(1).max(1);
        let response = self
            .control
            .as_mut()
            .ok_or(Error::Queue)?
            .transact(&self.pci, opcode, payload, capacity, fence, context, ring)?;
        let code = get_u32(response, 0);
        let flags = get_u32(response, 4);
        if flags & 1 == 0
            || u64::from_le_bytes(response[8..16].try_into().unwrap()) != fence
            || get_u32(response, 16) != context
        {
            return Err(Error::Queue);
        }
        if code != expected {
            return Err(Error::Response {
                command: opcode,
                code,
            });
        }
        Ok(response)
    }

    fn command(&mut self, opcode: u32, payload: &[u8]) -> Result<(), Error> {
        self.control(opcode, payload, HEADER, OK_NODATA)?;
        Ok(())
    }

    pub(super) fn command_unfenced(&mut self, opcode: u32, payload: &[u8]) -> Result<(), Error> {
        let response = self
            .control
            .as_mut()
            .ok_or(Error::Queue)?
            .transact(&self.pci, opcode, payload, HEADER, 0, 0, None)?;
        let code = get_u32(response, 0);
        if code != OK_NODATA {
            return Err(Error::Response {
                command: opcode,
                code,
            });
        }
        Ok(())
    }

    fn displays(&mut self) -> Result<(u16, Option<(u32, u32)>), Error> {
        let count = self.pci.scanout_count()?;
        if count > MAX_SCANOUTS {
            return Err(Error::Display);
        }
        let response = self.control(GET_DISPLAY_INFO, &[], DISPLAY_INFO_LEN, OK_DISPLAY_INFO)?;
        if response.len() != DISPLAY_INFO_LEN {
            return Err(Error::Display);
        }
        let mut enabled = 0;
        let mut preferred = None;
        for (index, mode) in response[HEADER..].chunks_exact(24).take(count).enumerate() {
            let (width, height) = (get_u32(mode, 8), get_u32(mode, 12));
            if get_u32(mode, 16) != 0 && width != 0 && height != 0 {
                enabled |= 1 << index;
                if width <= MAX_DIMENSION && height <= MAX_DIMENSION {
                    preferred.get_or_insert((width, height));
                }
            }
        }
        Ok((enabled, preferred))
    }

    fn bind_outputs(&mut self, enabled: u16) -> Result<(), Error> {
        self.edid = 0;
        for id in 0..MAX_SCANOUTS as u32 {
            let bit = 1 << id;
            let is_enabled = enabled & bit != 0;
            if !is_enabled && self.active & bit == 0 {
                continue;
            }
            let mut request = [0; 24];
            if is_enabled {
                put_u32(&mut request, 8, self.width);
                put_u32(&mut request, 12, self.height);
                put_u32(&mut request, 20, DESKTOP);
            }
            put_u32(&mut request, 16, id);
            self.command(SET_SCANOUT, &request)?;
            if is_enabled && self.features & FEATURE_EDID != 0 && self.read_edid(id)? {
                self.edid |= bit;
            }
        }
        self.active = enabled;
        Ok(())
    }

    fn read_edid(&mut self, id: u32) -> Result<bool, Error> {
        let mut request = [0; 8];
        put_u32(&mut request, 0, id);
        let response = match self.control(GET_EDID, &request, EDID_OFFSET + EDID_MAX, OK_EDID) {
            Ok(response) => response,
            Err(Error::Response { .. }) => return Ok(false),
            Err(error) => return Err(error),
        };
        if response.len() < EDID_OFFSET {
            return Ok(false);
        }
        let len = get_u32(response, HEADER) as usize;
        Ok(response
            .get(EDID_OFFSET..EDID_OFFSET + len)
            .is_some_and(valid_edid))
    }

    fn create_resource(
        &mut self,
        id: u32,
        format: u32,
        width: u32,
        height: u32,
        address: u64,
    ) -> Result<(), Error> {
        let mut create = [0; 16];
        put_u32(&mut create, 0, id);
        put_u32(&mut create, 4, format);
        put_u32(&mut create, 8, width);
        put_u32(&mut create, 12, height);
        self.command(RESOURCE_CREATE_2D, &create)?;

        self.attach_backing(id, width * height * 4, address)
    }

    fn attach_backing(&mut self, id: u32, len: u32, address: u64) -> Result<(), Error> {
        let mut attach = [0; 24];
        put_u32(&mut attach, 0, id);
        put_u32(&mut attach, 4, 1);
        attach[8..16].copy_from_slice(&address.to_le_bytes());
        put_u32(&mut attach, 16, len);
        self.command(RESOURCE_ATTACH_BACKING, &attach)
    }

    fn transfer(&mut self, id: u32, width: u32, height: u32) -> Result<(), Error> {
        let mut request = [0; 32];
        put_u32(&mut request, 8, width);
        put_u32(&mut request, 12, height);
        put_u32(&mut request, 24, id);
        self.command(TRANSFER_TO_HOST_2D, &request)
    }

    fn present(&mut self) -> Result<(), Error> {
        if self.active == 0 {
            return Ok(());
        }
        self.transfer(DESKTOP, self.width, self.height)?;
        let mut request = [0; 24];
        put_u32(&mut request, 8, self.width);
        put_u32(&mut request, 12, self.height);
        put_u32(&mut request, 16, DESKTOP);
        self.command(RESOURCE_FLUSH, &request)
    }

    fn cursor_cmd(&mut self, opcode: u32, output: u32, resource: u32) -> Result<(), Error> {
        let mut request = [0; 32];
        put_u32(&mut request, 0, output);
        put_u32(&mut request, 4, self.pointer.0);
        put_u32(&mut request, 8, self.pointer.1);
        put_u32(&mut request, 16, resource);
        self.cursor
            .as_mut()
            .ok_or(Error::Queue)?
            .transact(&self.pci, opcode, &request, 0, 0, 0, None)?;
        Ok(())
    }

    fn update_pointer(&mut self) -> Result<(), Error> {
        let dx = POINTER_X.swap(0, Ordering::Relaxed);
        let dy = POINTER_Y.swap(0, Ordering::Relaxed);
        let moved = dx != 0 || dy != 0;
        if !moved && !self.cursor_ready {
            return Ok(());
        }
        self.pointer = (
            move_axis(self.pointer.0, dx, self.width),
            move_axis(self.pointer.1, dy, self.height),
        );
        let output = (self.active != 0).then(|| self.active.trailing_zeros());
        if self.pointer_output != output
            && let Some(old_output) = self.pointer_output.take()
        {
            self.cursor_cmd(UPDATE_CURSOR, old_output, 0)?;
        }
        let Some(output) = output else { return Ok(()) };
        if !self.cursor_ready {
            let image = self.cursor_image.as_ref().ok_or(Error::Dma)?;
            for y in 0..26usize {
                for x in 0..=(y * 2 / 3) {
                    let outline = x == 0 || x == y * 2 / 3 || y == 25;
                    let color = if outline {
                        0xff00_0000u32
                    } else {
                        0xffff_ffffu32
                    };
                    unsafe {
                        image
                            .as_ptr()
                            .cast::<u32>()
                            .add(y * CURSOR_SIZE as usize + x)
                            .write(color)
                    };
                }
            }
            let address = image.physical_address();
            self.create_resource(CURSOR, B8G8R8A8, CURSOR_SIZE, CURSOR_SIZE, address)?;
            self.transfer(CURSOR, CURSOR_SIZE, CURSOR_SIZE)?;
            self.cursor_ready = true;
        }
        if self.pointer_output != Some(output) {
            self.cursor_cmd(UPDATE_CURSOR, output, CURSOR)?;
            self.pointer_output = Some(output);
        } else if moved {
            self.cursor_cmd(MOVE_CURSOR, output, CURSOR)?;
        }
        Ok(())
    }

    fn poll(&mut self, ticks: usize) -> Result<(), Error> {
        if self.virgl.is_some() {
            let mut clients = core::mem::take(&mut self.virgl_clients);
            let result = clients.poll(self);
            self.virgl_clients = clients;
            result?;
        }
        if ticks.wrapping_sub(self.last_present) < PRESENT_TICKS {
            return Ok(());
        }
        self.last_present = ticks;
        if self.pci.take_display_event() {
            let (enabled, _) = self.displays()?;
            self.bind_outputs(enabled)?;
        }
        self.update_pointer()?;
        self.present()
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if !self.pci.reset() {
            // A device that did not acknowledge reset might still access every published DMA area.
            core::mem::forget(self.control.take());
            core::mem::forget(self.cursor.take());
            core::mem::forget(self.desktop.take());
            core::mem::forget(self.cursor_image.take());
            core::mem::forget(self.virgl_backing.take());
            core::mem::forget(core::mem::take(&mut self.virgl_clients));
        }
    }
}

pub fn init() -> Result<Option<InitInfo>, Error> {
    let mut gpu = None;
    let mut last_error = None;
    doit(|_, _, _, config| {
        if gpu.is_none() && config.read_u32(0) == VIRTIO_GPU_PCI_ID {
            match Gpu::start(config) {
                Ok(device) => gpu = Some(device),
                Err(error) => last_error = Some(error),
            }
        }
    });
    let Some(mut gpu) = gpu else {
        return last_error.map_or(Ok(None), Err);
    };
    let venus = match gpu.venus_selftest() {
        Ok(result) => result.map(Ok),
        Err(error @ (Error::Venus(_) | Error::VenusVk { .. } | Error::Response { .. })) => {
            Some(Err(error))
        }
        Err(error) => return Err(error),
    };
    let info = InitInfo {
        width: gpu.width,
        height: gpu.height,
        scanouts: gpu.active.count_ones(),
        edid: gpu.edid.count_ones(),
        virgl: gpu.virgl,
        venus,
    };
    let desktop = gpu.desktop.as_ref().ok_or(Error::Dma)?;
    FRAMEBUFFER.call_once(|| FrameBuffer {
        addr: desktop.virtual_address() as usize,
        pitch: gpu.width as usize * 4,
        width: gpu.width as usize,
        height: gpu.height as usize,
    });
    *GPU.lock() = Some(gpu);
    if info.virgl.is_some() {
        virgl_user::enable();
    }
    if matches!(&info.venus, Some(Ok(venus)) if venus.host_visible_bytes >= virgl_user::VENUS_WINDOW_BYTES)
    {
        virgl_user::enable_venus();
    }
    Ok(Some(info))
}

pub(crate) fn framebuffer() -> Option<FrameBuffer> {
    FRAMEBUFFER.get().copied()
}

pub(crate) fn pointer_motion(x: isize, y: isize) {
    POINTER_X.fetch_add(x, Ordering::Relaxed);
    POINTER_Y.fetch_add(y, Ordering::Relaxed);
}

pub fn poll() {
    let ticks = crate::task::sched::TOTAL_TICKS.load(Ordering::Relaxed);
    let error = {
        let mut gpu = GPU.lock();
        if let Some(gpu) = gpu.as_mut()
            && !gpu.failed
            && let Err(error) = gpu.poll(ticks)
        {
            gpu.failed = true;
            virgl_user::disable();
            gpu.pci.reset();
            Some(error)
        } else {
            None
        }
    };
    if let Some(error) = error {
        crate::println!("[WARN] virtio-gpu: scanout stopped: {error:?}");
    }
}

fn alloc_pixels(width: u32, height: u32) -> Result<DmaBuffer, Error> {
    let bytes = width as usize * height as usize * 4;
    DmaBuffer::new(bytes, PAGE_SIZE).map_err(|_| Error::Dma)
}

fn move_axis(pos: u32, delta: isize, limit: u32) -> u32 {
    (pos as isize)
        .saturating_add(delta)
        .clamp(0, limit as isize - 1) as u32
}

fn valid_edid(bytes: &[u8]) -> bool {
    if bytes.len() < 128
        || bytes.len() > EDID_MAX
        || bytes[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
    {
        return false;
    }
    let advertised_len = (usize::from(bytes[126]) + 1) * 128;
    // QEMU can report the full EDID array size even when only the advertised blocks are populated.
    bytes.get(..advertised_len).is_some_and(|blocks| {
        blocks
            .chunks_exact(128)
            .all(|block| block.iter().copied().fold(0u8, u8::wrapping_add) == 0)
    })
}

fn get_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

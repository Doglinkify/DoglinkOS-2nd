mod backend;
mod display;
mod swapchain;
mod types;

pub use display::*;
pub use swapchain::*;
pub use types::*;

use core::ffi::{CStr, c_char};

use super::*;

pub(super) const SURFACE: u32 = 1;
pub(super) const DISPLAY: u32 = 2;
pub(super) const SWAPCHAIN: u32 = 4;
pub(super) const INSTANCE_EXTENSIONS: &[(&[u8], u32, u32)] = &[
    (b"VK_KHR_surface", SURFACE, 1),
    (b"VK_KHR_display", DISPLAY, 1),
];
pub(super) const DEVICE_EXTENSIONS: &[(&[u8], u32, u32)] = &[(b"VK_KHR_swapchain", SWAPCHAIN, 1)];

pub(super) unsafe fn extension_flags(
    count: u32,
    names: *const *const c_char,
    allowed: &[(&[u8], u32, u32)],
) -> Result<u32, VkResult> {
    if count == 0 {
        return Ok(0);
    }
    if names.is_null() || count as usize > allowed.len() {
        return Err(VK_ERROR_EXTENSION_NOT_PRESENT);
    }
    let mut mask = 0;
    for &ptr in unsafe { core::slice::from_raw_parts(names, count as usize) } {
        if ptr.is_null() {
            return Err(VK_ERROR_EXTENSION_NOT_PRESENT);
        }
        let name = unsafe { CStr::from_ptr(ptr) }.to_bytes();
        let (_, flag, _) = allowed
            .iter()
            .find(|entry| name == entry.0)
            .ok_or(VK_ERROR_EXTENSION_NOT_PRESENT)?;
        mask |= flag;
    }
    Ok(mask)
}

pub(super) unsafe fn extensions(
    layer: *const c_char,
    count: *mut u32,
    out: *mut VkExtensionProperties,
    supported: &[(&[u8], u32, u32)],
) -> VkResult {
    if !layer.is_null() {
        return VK_ERROR_LAYER_NOT_PRESENT;
    }
    if count.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    if out.is_null() {
        unsafe { count.write(supported.len() as u32) };
        return VK_SUCCESS;
    }
    let n = (unsafe { count.read() } as usize).min(supported.len());
    for (i, (name, _, spec_version)) in supported[..n].iter().enumerate() {
        let mut entry = VkExtensionProperties {
            extension_name: [0; 256],
            spec_version: *spec_version,
        };
        for (dst, src) in entry.extension_name.iter_mut().zip(*name) {
            *dst = *src as c_char;
        }
        unsafe { out.add(i).write(entry) };
    }
    unsafe { count.write(n as u32) };
    if n < supported.len() {
        VK_INCOMPLETE
    } else {
        VK_SUCCESS
    }
}

unsafe fn list<T: Copy>(count: *mut u32, out: *mut T, values: &[T]) -> Result<(), VkResult> {
    require(!count.is_null())?;
    if out.is_null() {
        unsafe { count.write(values.len() as u32) };
        return Ok(());
    }
    let n = (unsafe { count.read() } as usize).min(values.len());
    unsafe { core::ptr::copy_nonoverlapping(values.as_ptr(), out, n) };
    unsafe { count.write(n as u32) };
    if n == values.len() {
        Ok(())
    } else {
        Err(VK_INCOMPLETE)
    }
}

const CHAINS: usize = 2;
const MIN_IMAGES: u32 = 2;
const MAX_IMAGES: usize = 3;
const DISPLAY_HANDLE: VkDisplayKHR = 1;
const MODE_HANDLE: VkDisplayModeKHR = 2;

#[derive(Clone, Copy)]
struct Surface {
    handle: VkSurfaceKHR,
    extent: VkExtent2D,
}

#[derive(Clone, Copy)]
struct Swapchain {
    handle: VkSwapchainKHR,
    surface: VkSurfaceKHR,
    extent: VkExtent2D,
    images: [VkImage; MAX_IMAGES],
    len: usize,
    in_use: u32,
    ready: u32,
    last: usize,
    retired: bool,
}

pub(super) struct Wsi {
    pub(super) instance_flags: u32,
    pub(super) device_flags: u32,
    surface: Option<Surface>,
    chains: [Option<Swapchain>; CHAINS],
    staging: Option<backend::Staging>,
    next_handle: u64,
}

impl Wsi {
    pub(super) const fn new() -> Self {
        Self {
            instance_flags: 0,
            device_flags: 0,
            surface: None,
            chains: [None; CHAINS],
            staging: None,
            next_handle: 0x100,
        }
    }

    fn handle(&mut self) -> u64 {
        let handle = self.next_handle;
        self.next_handle += 1;
        handle
    }

    fn surface(&self, handle: VkSurfaceKHR) -> Result<Surface, VkResult> {
        self.surface
            .filter(|surface| surface.handle == handle)
            .ok_or(VK_ERROR_SURFACE_LOST_KHR)
    }

    fn chain(&self, handle: VkSwapchainKHR) -> Result<usize, VkResult> {
        self.chains
            .iter()
            .position(|chain| chain.is_some_and(|chain| chain.handle == handle))
            .ok_or(VK_ERROR_OUT_OF_DATE_KHR)
    }

    pub(super) fn image(&self, handle: VkImage) -> Result<u32, VkResult> {
        for (slot, chain) in self.chains.iter().enumerate() {
            if let Some(chain) = chain {
                if let Some(index) = chain.images[..chain.len]
                    .iter()
                    .position(|&image| image == handle)
                {
                    require(chain.in_use & (1 << index) != 0)?;
                    return Ok(backend::image_id(slot, index));
                }
            }
        }
        Err(VK_ERROR_FEATURE_NOT_PRESENT)
    }

    pub(super) fn image_bit(&self, image: VkImage) -> Result<u32, VkResult> {
        let id = self.image(image)?;
        Ok(1 << (id - 0x300))
    }

    pub(super) fn image_extent(&self, image: VkImage) -> Result<VkExtent2D, VkResult> {
        for chain in self.chains.iter().flatten() {
            if chain.images[..chain.len].contains(&image) {
                return Ok(chain.extent);
            }
        }
        Err(VK_ERROR_FEATURE_NOT_PRESENT)
    }

    pub(super) fn check_submission(&self, images: u32) -> Result<(), VkResult> {
        let acquired = self
            .chains
            .iter()
            .enumerate()
            .fold(0, |mask, (slot, chain)| {
                mask | (chain.map_or(0, |chain| chain.in_use) << (slot * MAX_IMAGES))
            });
        require(images & !acquired == 0)
    }

    pub(super) fn submitted(&mut self, touched: u32, present: u32) {
        for (slot, chain) in self.chains.iter_mut().enumerate() {
            if let Some(chain) = chain {
                let shift = slot * MAX_IMAGES;
                let mask = ((1 << MAX_IMAGES) - 1) << shift;
                chain.ready =
                    (chain.ready & !((touched & mask) >> shift)) | ((present & mask) >> shift);
            }
        }
    }
}

impl State {
    pub(super) fn display_extent(&mut self) -> Result<VkExtent2D, VkResult> {
        let reply = self.call(wire::DISPLAY_INFO, &[])?;
        let extent = VkExtent2D {
            width: reply.u32(4)?,
            height: reply.u32(8)?,
        };
        if extent.width == 0 || extent.height == 0 {
            return Err(VK_ERROR_SURFACE_LOST_KHR);
        }
        Ok(extent)
    }

    pub(super) fn destroy_wsi_device(&mut self) {
        for slot in 0..CHAINS {
            if let Some(chain) = self.wsi.chains[slot].take() {
                for i in 0..chain.len {
                    backend::destroy_image(self, slot, i);
                }
            }
        }
        if let Some(staging) = self.wsi.staging.take() {
            staging.destroy(self);
        }
        self.wsi.device_flags = 0;
    }
}

//! Statically linked Vulkan ICD for DoglinkOS. It implements only the commands
//! documented in the Vulkan ICD guide, not a conformant global Vulkan runtime.
//! The exported functions use the Vulkan C ABI and its pointer validity rules.

#![allow(non_snake_case)]

mod buffer;
mod dispatch;
mod sync;
mod transport;
mod types;
mod wsi;

use core::{
    cell::UnsafeCell,
    ffi::{c_char, c_void},
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{sys_getticks, virgl::abi::venus as wire};
pub use buffer::*;
pub use dispatch::*;
pub use sync::*;
use transport::{Reply, Transport};
pub use types::*;
pub use wsi::*;

const INSTANCE: u32 = 1;
const DEVICE: u32 = 0x20;
const QUEUE: u32 = 0x21;
const COMMAND_POOL: u32 = 0x22;
const COMMAND_BUFFER: u32 = 0x23;
const QUERY_POOL: u32 = 0x24;
const FENCE: u32 = 0x25;

#[derive(Clone, Copy, PartialEq)]
enum CommandState {
    Missing,
    Allocated,
    Recording,
    Executable,
    Pending,
    Spent,
}

struct State {
    transport: Option<Transport>,
    instance: Dispatch,
    physical: [Dispatch; wire::MAX_DEVICES],
    device: Dispatch,
    queue: Dispatch,
    buffer: Dispatch,
    physical_count: Option<usize>,
    physical_for_device: u32,
    family: Option<u32>,
    queue_live: bool,
    pool_flags: Option<VkFlags>,
    query_count: u32,
    command: CommandState,
    timestamp_bits: u32,
    one_time: bool,
    host_pending: bool,
    gpu_buffer: bool,
    gpu_buffer_size: VkDeviceSize,
    gpu_buffer_usage: VkFlags,
    gpu_memory: bool,
    gpu_memory_size: VkDeviceSize,
    gpu_memory_type: u32,
    gpu_memory_bound: bool,
    failed_recording: bool,
    recorded_images: u32,
    recorded_present: u32,
    sync: sync::Objects,
    wsi: wsi::Wsi,
}

impl State {
    const fn new() -> Self {
        Self {
            transport: None,
            instance: Dispatch::new(),
            physical: [const { Dispatch::new() }; wire::MAX_DEVICES],
            device: Dispatch::new(),
            queue: Dispatch::new(),
            buffer: Dispatch::new(),
            physical_count: None,
            physical_for_device: 0,
            family: None,
            queue_live: false,
            pool_flags: None,
            query_count: 0,
            command: CommandState::Missing,
            timestamp_bits: 0,
            one_time: false,
            host_pending: false,
            gpu_buffer: false,
            gpu_buffer_size: 0,
            gpu_buffer_usage: 0,
            gpu_memory: false,
            gpu_memory_size: 0,
            gpu_memory_type: 0,
            gpu_memory_bound: false,
            failed_recording: false,
            recorded_images: 0,
            recorded_present: 0,
            sync: sync::Objects::new(),
            wsi: wsi::Wsi::new(),
        }
    }

    fn instance_is(&mut self, handle: VkInstance) -> bool {
        self.transport.is_some() && core::ptr::eq(&self.instance, handle)
    }

    fn device_is(&mut self, handle: VkDevice) -> bool {
        self.family.is_some() && core::ptr::eq(&self.device, handle)
    }

    fn queue_is(&mut self, handle: VkQueue) -> bool {
        self.queue_live && core::ptr::eq(&self.queue, handle)
    }

    fn buffer_is(&mut self, handle: VkCommandBuffer) -> bool {
        self.command != CommandState::Missing && core::ptr::eq(&self.buffer, handle)
    }

    fn physical_id(&self, handle: VkPhysicalDevice) -> Result<u32, VkResult> {
        self.physical[..self.physical_count.unwrap_or(0)]
            .iter()
            .position(|obj| core::ptr::eq(obj, handle))
            .map(|index| wire::FIRST_PHYSICAL + index as u32)
            .ok_or(VK_ERROR_INITIALIZATION_FAILED)
    }

    fn call(&mut self, op: u32, args: &[u32]) -> Result<Reply, VkResult> {
        self.transport
            .as_mut()
            .ok_or(VK_ERROR_DEVICE_LOST)?
            .call(op, args)
    }

    fn enumerate(&mut self) -> Result<usize, VkResult> {
        if let Some(count) = self.physical_count {
            return Ok(count);
        }
        let reply = self.call(wire::ENUM_PHYSICAL, &[INSTANCE, 0])?;
        reply.success()?;
        if reply.u64(8)? != 1 || reply.u64(20)? != 0 {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        let count = (reply.u32(16)? as usize).min(wire::MAX_DEVICES);
        if count == 0 {
            self.physical_count = Some(0);
            return Ok(0);
        }
        let reply = self.call(wire::ENUM_PHYSICAL, &[INSTANCE, count as u32])?;
        let status = reply.status()?;
        if status != VK_SUCCESS && status != VK_INCOMPLETE {
            return Err(status);
        }
        let written = reply.u32(16)? as usize;
        if reply.u64(8)? != 1 || reply.u64(20)? != written as u64 || written > count {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        for i in 0..written {
            if reply.u64(28 + i * 8)? != u64::from(wire::FIRST_PHYSICAL) + i as u64 {
                return Err(VK_ERROR_DEVICE_LOST);
            }
        }
        self.physical_count = Some(written);
        Ok(written)
    }

    fn families(
        &mut self,
        physical: u32,
        output: &mut [VkQueueFamilyProperties; wire::MAX_FAMILIES],
    ) -> Result<usize, VkResult> {
        let reply = self.call(wire::GET_QUEUE_FAMILIES, &[physical, 0])?;
        if reply.u64(4)? != 1 || reply.u64(16)? != 0 {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        let count = (reply.u32(12)? as usize).min(output.len());
        if count == 0 {
            return Ok(0);
        }
        let reply = self.call(wire::GET_QUEUE_FAMILIES, &[physical, count as u32])?;
        let written = reply.u32(12)? as usize;
        if reply.u64(4)? != 1 || reply.u64(16)? != written as u64 || written > count {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        for (i, props) in output[..written].iter_mut().enumerate() {
            let at = 24 + i * 24;
            *props = VkQueueFamilyProperties {
                queue_flags: reply.u32(at)?,
                queue_count: reply.u32(at + 4)?.min(1),
                timestamp_valid_bits: reply.u32(at + 8)?,
                min_image_transfer_granularity: VkExtent3D {
                    width: reply.u32(at + 12)?,
                    height: reply.u32(at + 16)?,
                    depth: reply.u32(at + 20)?,
                },
            };
        }
        Ok(written)
    }

    fn ensure_queue(&mut self, family: u32) -> Result<(), VkResult> {
        if !self.queue_live {
            let reply = self.call(wire::GET_QUEUE, &[DEVICE, family, QUEUE])?;
            if reply.u64(4)? != 1 || reply.u64(12)? != u64::from(QUEUE) {
                return Err(VK_ERROR_DEVICE_LOST);
            }
            self.queue_live = true;
        }
        Ok(())
    }

    fn submit_fenced(&mut self, buffer: u32) -> Result<(), VkResult> {
        if self.host_pending {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        self.call(wire::CREATE_FENCE, &[DEVICE, FENCE])?
            .handle(FENCE)?;
        let result = self
            .call(wire::QUEUE_SUBMIT, &[QUEUE, buffer, FENCE])
            .and_then(|reply| reply.success());
        if result.is_ok() || result == Err(VK_ERROR_DEVICE_LOST) {
            self.host_pending = true;
        } else {
            let _ = self.call(wire::DESTROY_FENCE, &[DEVICE, FENCE]);
        }
        result
    }

    fn wait_fence(&mut self) -> Result<(), VkResult> {
        if !self.host_pending {
            return Ok(());
        }
        let start = sys_getticks();
        loop {
            match self
                .call(wire::GET_FENCE_STATUS, &[DEVICE, FENCE])?
                .status()?
            {
                VK_SUCCESS => break,
                VK_NOT_READY if sys_getticks().wrapping_sub(start) < 500 => (),
                VK_NOT_READY => return Err(VK_ERROR_DEVICE_LOST),
                error => return Err(error),
            }
        }
        self.call(wire::DESTROY_FENCE, &[DEVICE, FENCE])?;
        self.host_pending = false;
        Ok(())
    }

    fn wait(&mut self) -> Result<(), VkResult> {
        self.wait_fence()?;
        if self.command != CommandState::Pending {
            return Ok(());
        }
        self.wsi
            .submitted(self.recorded_images, self.recorded_present);
        self.command = if self.one_time {
            CommandState::Spent
        } else {
            CommandState::Executable
        };
        Ok(())
    }
}

struct Global {
    taken: AtomicBool,
    state: UnsafeCell<State>,
}

unsafe impl Sync for Global {}

static GLOBAL: Global = Global {
    taken: AtomicBool::new(false),
    state: UnsafeCell::new(State::new()),
};

struct Unlock;
impl Drop for Unlock {
    fn drop(&mut self) {
        GLOBAL.taken.store(false, Ordering::Release)
    }
}

fn access<T>(fallback: T, f: impl FnOnce(&mut State) -> T) -> T {
    if GLOBAL
        .taken
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return fallback;
    }
    let _unlock = Unlock;
    f(unsafe { &mut *GLOBAL.state.get() })
}

fn call(f: impl FnOnce(&mut State) -> Result<(), VkResult>) -> VkResult {
    access(VK_ERROR_INITIALIZATION_FAILED, |state| match f(state) {
        Ok(()) => VK_SUCCESS,
        Err(error) => error,
    })
}

fn require(valid: bool) -> Result<(), VkResult> {
    if valid {
        Ok(())
    } else {
        Err(VK_ERROR_FEATURE_NOT_PRESENT)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateInstanceVersion(version: *mut u32) -> VkResult {
    if version.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    unsafe { version.write(VK_API_VERSION_1_0) };
    VK_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateInstanceLayerProperties(
    count: *mut u32,
    _: *mut VkLayerProperties,
) -> VkResult {
    if count.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    unsafe { count.write(0) };
    VK_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateInstanceExtensionProperties(
    layer: *const c_char,
    count: *mut u32,
    out: *mut VkExtensionProperties,
) -> VkResult {
    unsafe { wsi::extensions(layer, count, out, wsi::INSTANCE_EXTENSIONS) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateDeviceExtensionProperties(
    physical: VkPhysicalDevice,
    layer: *const c_char,
    count: *mut u32,
    out: *mut VkExtensionProperties,
) -> VkResult {
    call(|s| {
        s.physical_id(physical)?;
        let supported = if s.display_extent().is_ok() {
            wsi::DEVICE_EXTENSIONS
        } else {
            &[]
        };
        match unsafe { wsi::extensions(layer, count, out, supported) } {
            VK_SUCCESS => Ok(()),
            status => Err(status),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateInstance(
    info: *const VkInstanceCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkInstance,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            info.s_type == VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
                && info.p_next.is_null()
                && info.flags == 0
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if info.enabled_layer_count != 0 {
            return Err(VK_ERROR_LAYER_NOT_PRESENT);
        }
        let extensions = unsafe {
            wsi::extension_flags(
                info.enabled_extension_count,
                info.enabled_extension_names,
                wsi::INSTANCE_EXTENSIONS,
            )
        }?;
        if extensions & wsi::DISPLAY != 0 && extensions & wsi::SURFACE == 0 {
            return Err(VK_ERROR_EXTENSION_NOT_PRESENT);
        }
        if let Some(app) = unsafe { info.application_info.as_ref() } {
            require(app.s_type == VK_STRUCTURE_TYPE_APPLICATION_INFO && app.p_next.is_null())?;
            if app.api_version & !0xfff > VK_API_VERSION_1_0 {
                return Err(VK_ERROR_INCOMPATIBLE_DRIVER);
            }
        }
        if s.transport.is_some() {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        let mut dev = Transport::open()?;
        let created = (|| {
            let version = dev.call(wire::ENUM_INSTANCE_VERSION, &[])?;
            version.success()?;
            if version.u64(8)? != 1 || version.u32(16)? < (1 << 22) | (1 << 12) {
                return Err(VK_ERROR_INCOMPATIBLE_DRIVER);
            }
            dev.call(wire::CREATE_INSTANCE, &[INSTANCE])?
                .handle(INSTANCE)
        })();
        if let Err(error) = created {
            dev.close();
            return Err(error);
        }
        s.transport = Some(dev);
        s.wsi.instance_flags = extensions;
        unsafe { out.write(&mut s.instance) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroyInstance(
    instance: VkInstance,
    alloc: *const VkAllocationCallbacks,
) {
    access((), |s| {
        if !s.instance_is(instance) || s.family.is_some() || !alloc.is_null() {
            return;
        }
        let mut dev = s.transport.take().unwrap();
        let _ = dev.call(wire::DESTROY_INSTANCE, &[INSTANCE]);
        dev.close();
        *s = State::new();
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumeratePhysicalDevices(
    instance: VkInstance,
    count: *mut u32,
    out: *mut VkPhysicalDevice,
) -> VkResult {
    call(|s| {
        require(s.instance_is(instance) && !count.is_null())?;
        let found = s.enumerate()?;
        if out.is_null() {
            unsafe { count.write(found as u32) };
            return Ok(());
        }
        let n = found.min(unsafe { count.read() } as usize);
        for (i, device) in s.physical[..n].iter_mut().enumerate() {
            unsafe { out.add(i).write(device) };
        }
        unsafe { count.write(n as u32) };
        if n < found {
            return Err(VK_INCOMPLETE);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceQueueFamilyProperties(
    physical: VkPhysicalDevice,
    count: *mut u32,
    out: *mut VkQueueFamilyProperties,
) {
    if count.is_null() {
        return;
    }
    let capacity = if out.is_null() {
        0
    } else {
        (unsafe { count.read() }) as usize
    };
    unsafe { count.write(0) };
    access((), |s| {
        let Ok(id) = s.physical_id(physical) else {
            return;
        };
        let mut props = [VkQueueFamilyProperties::default(); wire::MAX_FAMILIES];
        let Ok(n) = s.families(id, &mut props) else {
            return;
        };
        if out.is_null() {
            unsafe { count.write(n as u32) };
            return;
        }
        let n = n.min(capacity);
        unsafe {
            core::ptr::copy_nonoverlapping(props.as_ptr(), out, n);
            count.write(n as u32);
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateDevice(
    physical: VkPhysicalDevice,
    info: *const VkDeviceCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkDevice,
) -> VkResult {
    call(|s| {
        let physical = s.physical_id(physical)?;
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            info.s_type == VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO
                && info.p_next.is_null()
                && info.flags == 0
                && info.queue_create_info_count == 1
                && info.enabled_features.is_null()
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if info.enabled_layer_count != 0 {
            return Err(VK_ERROR_LAYER_NOT_PRESENT);
        }
        let extensions = unsafe {
            wsi::extension_flags(
                info.enabled_extension_count,
                info.enabled_extension_names,
                wsi::DEVICE_EXTENSIONS,
            )
        }?;
        if extensions & wsi::SWAPCHAIN != 0
            && (s.wsi.instance_flags & wsi::SURFACE == 0 || s.display_extent().is_err())
        {
            return Err(VK_ERROR_EXTENSION_NOT_PRESENT);
        }
        if s.family.is_some() {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        let queue =
            unsafe { info.queue_create_infos.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            queue.s_type == VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO
                && queue.p_next.is_null()
                && queue.flags == 0
                && queue.queue_count == 1
                && !queue.queue_priorities.is_null(),
        )?;
        let priority = unsafe { queue.queue_priorities.read() };
        require((0.0..=1.0).contains(&priority))?;
        let family = queue.queue_family_index;
        let mut props = [VkQueueFamilyProperties::default(); wire::MAX_FAMILIES];
        let n = s.families(physical, &mut props)?;
        require(
            (family as usize) < n
                && props[family as usize].queue_count != 0
                && (extensions & wsi::SWAPCHAIN == 0
                    || props[family as usize].queue_flags & 1 != 0),
        )?;
        s.call(
            wire::CREATE_DEVICE,
            &[physical, DEVICE, family, priority.to_bits()],
        )?
        .handle(DEVICE)?;
        s.family = Some(family);
        s.physical_for_device = physical;
        s.wsi.device_flags = extensions;
        s.timestamp_bits = props[family as usize].timestamp_valid_bits;
        unsafe { out.write(&mut s.device) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroyDevice(
    device: VkDevice,
    alloc: *const VkAllocationCallbacks,
) {
    access((), |s| {
        if !s.device_is(device) || !alloc.is_null() {
            return;
        }
        if s.wait().is_err() {
            if let Some(mut transport) = s.transport.take() {
                transport.close();
            }
            *s = State::new();
            return;
        }
        s.destroy_wsi_device();
        if s.gpu_buffer {
            let _ = s.call(wire::DESTROY_BUFFER, &[DEVICE, buffer::GPU_BUFFER]);
        }
        if s.gpu_memory {
            let _ = s.call(wire::FREE_MEMORY, &[DEVICE, buffer::GPU_MEMORY]);
        }
        let _ = s.call(wire::DESTROY_DEVICE, &[DEVICE]);
        s.family = None;
        s.physical_for_device = 0;
        s.queue_live = false;
        s.pool_flags = None;
        s.sync.clear();
        s.gpu_buffer = false;
        s.gpu_buffer_size = 0;
        s.gpu_buffer_usage = 0;
        s.gpu_memory = false;
        s.gpu_memory_size = 0;
        s.gpu_memory_type = 0;
        s.gpu_memory_bound = false;
        s.query_count = 0;
        s.command = CommandState::Missing;
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDeviceQueue(
    device: VkDevice,
    family: u32,
    index: u32,
    out: *mut VkQueue,
) {
    if out.is_null() {
        return;
    }
    unsafe { out.write(null_mut()) };
    let _ = call(|s| {
        require(s.device_is(device) && s.family == Some(family) && index == 0)?;
        s.ensure_queue(family)?;
        unsafe { out.write(&mut s.queue) };
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateCommandPool(
    device: VkDevice,
    info: *const VkCommandPoolCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkCommandPool,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && s.family == Some(info.queue_family_index)
                && info.s_type == VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO
                && info.p_next.is_null()
                && info.flags & !3 == 0
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if s.pool_flags.is_some() {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        s.call(
            wire::CREATE_COMMAND_POOL,
            &[DEVICE, COMMAND_POOL, info.queue_family_index, info.flags],
        )?
        .handle(COMMAND_POOL)?;
        s.pool_flags = Some(info.flags);
        unsafe { out.write(u64::from(COMMAND_POOL)) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroyCommandPool(
    device: VkDevice,
    pool: VkCommandPool,
    alloc: *const VkAllocationCallbacks,
) {
    let _ = call(|s| {
        require(
            s.device_is(device)
                && s.pool_flags.is_some()
                && pool == u64::from(COMMAND_POOL)
                && s.command != CommandState::Pending
                && alloc.is_null(),
        )?;
        s.call(wire::DESTROY_COMMAND_POOL, &[DEVICE, COMMAND_POOL])?;
        s.pool_flags = None;
        s.command = CommandState::Missing;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkAllocateCommandBuffers(
    device: VkDevice,
    info: *const VkCommandBufferAllocateInfo,
    out: *mut VkCommandBuffer,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && s.pool_flags.is_some()
                && info.command_pool == u64::from(COMMAND_POOL)
                && info.s_type == VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO
                && info.p_next.is_null()
                && info.level == VK_COMMAND_BUFFER_LEVEL_PRIMARY
                && info.command_buffer_count == 1
                && !out.is_null(),
        )?;
        if s.command != CommandState::Missing {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        s.call(
            wire::ALLOCATE_COMMAND_BUFFER,
            &[DEVICE, COMMAND_POOL, COMMAND_BUFFER],
        )?
        .handle(COMMAND_BUFFER)?;
        s.command = CommandState::Allocated;
        unsafe { out.write(&mut s.buffer) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkFreeCommandBuffers(
    device: VkDevice,
    pool: VkCommandPool,
    count: u32,
    buffers: *const VkCommandBuffer,
) {
    if count == 0 {
        return;
    }
    let _ = call(|s| {
        require(
            s.device_is(device)
                && s.pool_flags.is_some()
                && pool == u64::from(COMMAND_POOL)
                && count == 1
                && !buffers.is_null()
                && s.command != CommandState::Pending
                && s.buffer_is(unsafe { buffers.read() }),
        )?;
        s.call(
            wire::FREE_COMMAND_BUFFER,
            &[DEVICE, COMMAND_POOL, COMMAND_BUFFER],
        )?;
        s.command = CommandState::Missing;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkBeginCommandBuffer(
    buffer: VkCommandBuffer,
    info: *const VkCommandBufferBeginInfo,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.buffer_is(buffer)
                && (s.command == CommandState::Allocated
                    || (matches!(s.command, CommandState::Executable | CommandState::Spent)
                        && s.pool_flags.is_some_and(|flags| {
                            flags & VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT != 0
                        })))
                && info.s_type == VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO
                && info.p_next.is_null()
                && info.inheritance_info.is_null()
                && info.flags & !1 == 0,
        )?;
        s.call(wire::BEGIN_COMMAND_BUFFER, &[COMMAND_BUFFER, info.flags])?
            .success()?;
        s.command = CommandState::Recording;
        s.one_time = info.flags & VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT != 0;
        s.failed_recording = false;
        s.recorded_images = 0;
        s.recorded_present = 0;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkResetCommandBuffer(
    buffer: VkCommandBuffer,
    flags: VkFlags,
) -> VkResult {
    call(|s| {
        require(
            s.buffer_is(buffer)
                && s.command != CommandState::Pending
                && flags & !1 == 0
                && s.pool_flags.is_some_and(|flags| {
                    flags & VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT != 0
                }),
        )?;
        s.call(wire::RESET_COMMAND_BUFFER, &[COMMAND_BUFFER, flags])?
            .success()?;
        s.command = CommandState::Allocated;
        s.recorded_images = 0;
        s.recorded_present = 0;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEndCommandBuffer(buffer: VkCommandBuffer) -> VkResult {
    call(|s| {
        require(s.buffer_is(buffer) && s.command == CommandState::Recording)?;
        s.call(wire::END_COMMAND_BUFFER, &[COMMAND_BUFFER])?
            .success()?;
        s.command = if s.failed_recording {
            CommandState::Spent
        } else {
            CommandState::Executable
        };
        if s.failed_recording {
            return Err(VK_ERROR_FEATURE_NOT_PRESENT);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateQueryPool(
    device: VkDevice,
    info: *const VkQueryPoolCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkQueryPool,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && s.timestamp_bits != 0
                && info.s_type == VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO
                && info.p_next.is_null()
                && info.flags == 0
                && info.query_type == VK_QUERY_TYPE_TIMESTAMP
                && (1..=wire::MAX_QUERIES).contains(&info.query_count)
                && info.pipeline_statistics == 0
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if s.query_count != 0 {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        s.call(
            wire::CREATE_QUERY_POOL,
            &[DEVICE, QUERY_POOL, info.query_count],
        )?
        .handle(QUERY_POOL)?;
        s.query_count = info.query_count;
        unsafe { out.write(u64::from(QUERY_POOL)) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroyQueryPool(
    device: VkDevice,
    pool: VkQueryPool,
    alloc: *const VkAllocationCallbacks,
) {
    let _ = call(|s| {
        require(
            s.device_is(device)
                && s.query_count != 0
                && pool == u64::from(QUERY_POOL)
                && s.command != CommandState::Pending
                && alloc.is_null(),
        )?;
        s.call(wire::DESTROY_QUERY_POOL, &[DEVICE, QUERY_POOL])?;
        s.query_count = 0;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdResetQueryPool(
    buffer: VkCommandBuffer,
    pool: VkQueryPool,
    first: u32,
    count: u32,
) {
    access((), |s| {
        if !s.buffer_is(buffer) || s.command != CommandState::Recording {
            return;
        }
        if pool != u64::from(QUERY_POOL)
            || count == 0
            || first
                .checked_add(count)
                .is_none_or(|end| end > s.query_count)
            || s.call(
                wire::RESET_QUERY_POOL,
                &[COMMAND_BUFFER, QUERY_POOL, first, count],
            )
            .is_err()
        {
            s.failed_recording = true;
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdWriteTimestamp(
    buffer: VkCommandBuffer,
    stage: VkFlags,
    pool: VkQueryPool,
    query: u32,
) {
    access((), |s| {
        if !s.buffer_is(buffer) || s.command != CommandState::Recording {
            return;
        }
        if pool != u64::from(QUERY_POOL)
            || query >= s.query_count
            || !matches!(
                stage,
                VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT | VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT
            )
            || s.call(
                wire::WRITE_TIMESTAMP,
                &[COMMAND_BUFFER, QUERY_POOL, query, stage],
            )
            .is_err()
        {
            s.failed_recording = true;
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkQueueSubmit(
    queue: VkQueue,
    count: u32,
    submits: *const VkSubmitInfo,
    fence: VkFence,
) -> VkResult {
    call(|s| {
        require(s.queue_is(queue) && count <= 1)?;
        let fence_mask = s.sync.unsignaled_fence(fence)?;
        s.wait()?;
        if count == 0 {
            s.sync.set(fence_mask, true);
            return Ok(());
        }
        let info = unsafe { submits.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.command == CommandState::Executable
                && info.s_type == VK_STRUCTURE_TYPE_SUBMIT_INFO
                && info.p_next.is_null()
                && (info.wait_semaphore_count == 0 || !info.wait_dst_stage_mask.is_null())
                && info.command_buffer_count == 1
                && !info.command_buffers.is_null()
                && s.buffer_is(unsafe { info.command_buffers.read() }),
        )?;
        let wait = unsafe {
            s.sync
                .semaphores(info.wait_semaphore_count, info.wait_semaphores, true)
        }?;
        let signal = unsafe {
            s.sync
                .semaphores(info.signal_semaphore_count, info.signal_semaphores, false)
        }?;
        s.wsi.check_submission(s.recorded_images)?;
        s.submit_fenced(COMMAND_BUFFER)?;
        s.command = CommandState::Pending;
        s.sync.set(wait, false);
        if signal | fence_mask != 0 {
            // One native queue: publish guest sync objects only after the host fence completes.
            s.wait()?;
            s.sync.set(signal | fence_mask, true);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkQueueWaitIdle(queue: VkQueue) -> VkResult {
    call(|s| {
        require(s.queue_is(queue))?;
        s.wait()
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDeviceWaitIdle(device: VkDevice) -> VkResult {
    call(|s| {
        require(s.device_is(device))?;
        s.wait()
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetQueryPoolResults(
    device: VkDevice,
    pool: VkQueryPool,
    first: u32,
    count: u32,
    size: usize,
    data: *mut c_void,
    stride: VkDeviceSize,
    flags: VkFlags,
) -> VkResult {
    call(|s| {
        require(
            s.device_is(device)
                && pool == u64::from(QUERY_POOL)
                && count != 0
                && first
                    .checked_add(count)
                    .is_some_and(|end| end <= s.query_count)
                && !data.is_null()
                && stride == 8
                && flags == VK_QUERY_RESULT_64_BIT
                && size >= count as usize * 8,
        )?;
        let reply = s.call(wire::GET_QUERY_RESULTS, &[DEVICE, QUERY_POOL, first, count])?;
        reply.success()?;
        let len = count as usize * 8;
        if reply.u64(8)? != len as u64 {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        unsafe { core::ptr::copy_nonoverlapping(reply.slice(16, len)?.as_ptr(), data.cast(), len) };
        Ok(())
    })
}

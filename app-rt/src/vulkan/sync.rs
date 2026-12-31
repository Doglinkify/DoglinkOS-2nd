use core::ffi::c_void;

use super::*;

const MAX_OBJECTS: usize = 16;
const FENCE_ID: u64 = 0x4000;
const SEMAPHORE_ID: u64 = 0x8000;

pub const VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: u32 = 8;
pub const VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO: u32 = 9;
pub const VK_FENCE_CREATE_SIGNALED_BIT: VkFlags = 1;

#[repr(C)]
pub struct VkFenceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
}

#[repr(C)]
pub struct VkSemaphoreCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
}

#[derive(Clone, Copy)]
struct Slot {
    handle: u64,
    signaled: bool,
}

pub(super) struct Objects {
    slots: [Option<Slot>; MAX_OBJECTS],
    next: u64,
}

impl Objects {
    pub(super) const fn new() -> Self {
        Self {
            slots: [None; MAX_OBJECTS],
            next: 1,
        }
    }

    pub(super) fn clear(&mut self) {
        self.slots.fill(None);
    }

    fn create(&mut self, class: u64, signaled: bool) -> Result<u64, VkResult> {
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or(VK_ERROR_TOO_MANY_OBJECTS)?;
        let handle = (self.next << 16) | class;
        self.next = self.next.checked_add(1).ok_or(VK_ERROR_TOO_MANY_OBJECTS)?;
        *slot = Some(Slot { handle, signaled });
        Ok(handle)
    }

    fn index(&self, handle: u64, class: u64) -> Result<usize, VkResult> {
        require(handle & 0xffff == class)?;
        self.slots
            .iter()
            .position(|slot| slot.is_some_and(|object| object.handle == handle))
            .ok_or(VK_ERROR_INITIALIZATION_FAILED)
    }

    fn signaled(&self, index: usize) -> bool {
        self.slots[index].unwrap().signaled
    }

    pub(super) fn set(&mut self, mask: u16, signaled: bool) {
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                slot.as_mut().unwrap().signaled = signaled;
            }
        }
    }

    pub(super) fn unsignaled_fence(&self, fence: VkFence) -> Result<u16, VkResult> {
        if fence == 0 {
            return Ok(0);
        }
        let index = self.index(fence, FENCE_ID)?;
        require(!self.signaled(index))?;
        Ok(1 << index)
    }

    pub(super) unsafe fn semaphores(
        &self,
        count: u32,
        semaphores: *const VkSemaphore,
        expected: bool,
    ) -> Result<u16, VkResult> {
        if count == 0 {
            return Ok(0);
        }
        require(!semaphores.is_null() && count <= MAX_OBJECTS as u32)?;
        let mut mask = 0;
        for &object in unsafe { core::slice::from_raw_parts(semaphores, count as usize) } {
            let index = self.index(object, SEMAPHORE_ID)?;
            let bit = 1 << index;
            require(self.signaled(index) == expected && mask & bit == 0)?;
            mask |= bit;
        }
        Ok(mask)
    }
}

pub(super) fn finish_timeout(timeout: u64) -> VkResult {
    if timeout == 0 {
        return VK_NOT_READY;
    }
    let ticks = timeout.div_ceil(10_000_000).saturating_add(1);
    let start = sys_getticks();
    while (sys_getticks().wrapping_sub(start) as u64) < ticks {
        core::hint::spin_loop();
    }
    VK_TIMEOUT
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateFence(
    device: VkDevice,
    info: *const VkFenceCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkFence,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && alloc.is_null()
                && !out.is_null()
                && info.s_type == VK_STRUCTURE_TYPE_FENCE_CREATE_INFO
                && info.p_next.is_null()
                && info.flags & !VK_FENCE_CREATE_SIGNALED_BIT == 0,
        )?;
        let fence = s
            .sync
            .create(FENCE_ID, info.flags & VK_FENCE_CREATE_SIGNALED_BIT != 0)?;
        unsafe { out.write(fence) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateSemaphore(
    device: VkDevice,
    info: *const VkSemaphoreCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkSemaphore,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && alloc.is_null()
                && !out.is_null()
                && info.s_type == VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO
                && info.p_next.is_null()
                && info.flags == 0,
        )?;
        let semaphore = s.sync.create(SEMAPHORE_ID, false)?;
        unsafe { out.write(semaphore) };
        Ok(())
    })
}

fn destroy(device: VkDevice, object: u64, class: u64, alloc: *const VkAllocationCallbacks) {
    let _ = call(|s| {
        require(s.device_is(device) && alloc.is_null())?;
        if object != 0 {
            let index = s.sync.index(object, class)?;
            s.sync.slots[index] = None;
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroyFence(
    device: VkDevice,
    fence: VkFence,
    alloc: *const VkAllocationCallbacks,
) {
    destroy(device, fence, FENCE_ID, alloc);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroySemaphore(
    device: VkDevice,
    semaphore: VkSemaphore,
    alloc: *const VkAllocationCallbacks,
) {
    destroy(device, semaphore, SEMAPHORE_ID, alloc);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetFenceStatus(device: VkDevice, fence: VkFence) -> VkResult {
    call(|s| {
        require(s.device_is(device))?;
        let index = s.sync.index(fence, FENCE_ID)?;
        if !s.sync.signaled(index) {
            return Err(VK_NOT_READY);
        }
        Ok(())
    })
}

fn fences(s: &State, count: u32, fences: *const VkFence) -> Result<u16, VkResult> {
    require(!fences.is_null() && (1..=MAX_OBJECTS as u32).contains(&count))?;
    let mut mask = 0;
    for &fence in unsafe { core::slice::from_raw_parts(fences, count as usize) } {
        mask |= 1 << s.sync.index(fence, FENCE_ID)?;
    }
    Ok(mask)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkResetFences(
    device: VkDevice,
    count: u32,
    input: *const VkFence,
) -> VkResult {
    call(|s| {
        require(s.device_is(device))?;
        let mask = fences(s, count, input)?;
        s.sync.set(mask, false);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkWaitForFences(
    device: VkDevice,
    count: u32,
    input: *const VkFence,
    wait_all: u32,
    timeout: u64,
) -> VkResult {
    call(|s| {
        require(s.device_is(device))?;
        let mask = fences(s, count, input)?;
        let signaled = (0..MAX_OBJECTS)
            .filter(|i| mask & (1 << i) != 0 && s.sync.signaled(*i))
            .fold(0, |bits, i| bits | (1 << i));
        if (wait_all != 0 && signaled == mask) || (wait_all == 0 && signaled != 0) {
            return Ok(());
        }
        Err(if timeout == 0 {
            VK_TIMEOUT
        } else {
            finish_timeout(timeout)
        })
    })
}

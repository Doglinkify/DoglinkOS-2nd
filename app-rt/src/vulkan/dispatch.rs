use core::{
    ffi::{CStr, c_char},
    mem::transmute,
};

use super::*;

macro_rules! procs {
    ($name:expr; $($entry:ident),* $(,)?) => {{
        $(if $name == stringify!($entry).as_bytes() {
            let address = $entry as *const ();
            return Some(unsafe { transmute::<*const (), unsafe extern "system" fn()>(address) });
        })*
        None::<unsafe extern "system" fn()>
    }};
}

fn global(name: &[u8]) -> PfnVkVoidFunction {
    procs!(name;
        vkGetInstanceProcAddr, vkCreateInstance, vkEnumerateInstanceVersion,
        vkEnumerateInstanceLayerProperties, vkEnumerateInstanceExtensionProperties,
    )
}

fn physical(name: &[u8], flags: u32) -> PfnVkVoidFunction {
    if flags & wsi::DISPLAY != 0 {
        procs!(name;
            vkGetPhysicalDeviceDisplayPropertiesKHR, vkGetPhysicalDeviceDisplayPlanePropertiesKHR,
            vkGetDisplayPlaneSupportedDisplaysKHR, vkGetDisplayModePropertiesKHR,
            vkCreateDisplayModeKHR, vkGetDisplayPlaneCapabilitiesKHR,
        );
    }
    if flags & wsi::SURFACE != 0 {
        procs!(name;
            vkGetPhysicalDeviceSurfaceSupportKHR, vkGetPhysicalDeviceSurfaceCapabilitiesKHR,
            vkGetPhysicalDeviceSurfaceFormatsKHR, vkGetPhysicalDeviceSurfacePresentModesKHR,
        );
    }
    procs!(name;
        vkGetPhysicalDeviceQueueFamilyProperties, vkEnumerateDeviceExtensionProperties, vkCreateDevice,
    )
}

fn instance(name: &[u8], flags: u32) -> PfnVkVoidFunction {
    if flags & wsi::DISPLAY != 0 {
        procs!(name; vkCreateDisplayPlaneSurfaceKHR);
    }
    if flags & wsi::SURFACE != 0 {
        procs!(name; vkDestroySurfaceKHR);
    }
    procs!(name; vkDestroyInstance, vkEnumeratePhysicalDevices, vkGetDeviceProcAddr)
}

fn device(name: &[u8], flags: u32) -> PfnVkVoidFunction {
    if flags & wsi::SWAPCHAIN != 0 {
        procs!(name; vkCreateSwapchainKHR, vkDestroySwapchainKHR, vkGetSwapchainImagesKHR,
            vkAcquireNextImageKHR, vkQueuePresentKHR,
        );
    }
    procs!(name;
        vkGetDeviceProcAddr, vkDestroyDevice, vkGetDeviceQueue, vkCreateCommandPool,
        vkDestroyCommandPool, vkAllocateCommandBuffers, vkFreeCommandBuffers,
        vkBeginCommandBuffer, vkEndCommandBuffer, vkResetCommandBuffer, vkCreateQueryPool, vkDestroyQueryPool,
        vkCmdResetQueryPool, vkCmdWriteTimestamp, vkQueueSubmit, vkQueueWaitIdle,
        vkDeviceWaitIdle, vkGetQueryPoolResults, vkCreateSemaphore, vkDestroySemaphore,
        vkCreateFence, vkDestroyFence, vkGetFenceStatus, vkResetFences, vkWaitForFences,
        vkCmdPipelineBarrier, vkCmdClearColorImage, vkCreateBuffer, vkDestroyBuffer,
        vkGetBufferMemoryRequirements, vkGetPhysicalDeviceMemoryProperties, vkAllocateMemory,
        vkFreeMemory, vkBindBufferMemory, vkCmdFillBuffer, vkCmdCopyBuffer,
        vkCmdCopyBufferToImage,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    handle: VkInstance,
    name: *const c_char,
) -> PfnVkVoidFunction {
    if name.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    global(name).or_else(|| {
        let flags = access(None, |s| {
            s.instance_is(handle).then_some(s.wsi.instance_flags)
        })?;
        instance(name, flags)
            .or_else(|| physical(name, flags))
            .or_else(|| {
                device(
                    name,
                    if flags & wsi::SURFACE != 0 {
                        wsi::SWAPCHAIN
                    } else {
                        0
                    },
                )
            })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    handle: VkDevice,
    name: *const c_char,
) -> PfnVkVoidFunction {
    if name.is_null() || handle.is_null() {
        return None;
    }
    let flags = access(None, |s| s.device_is(handle).then_some(s.wsi.device_flags))?;
    device(unsafe { CStr::from_ptr(name) }.to_bytes(), flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vk_icdGetInstanceProcAddr(
    handle: VkInstance,
    name: *const c_char,
) -> PfnVkVoidFunction {
    unsafe { vkGetInstanceProcAddr(handle, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vk_icdGetPhysicalDeviceProcAddr(
    handle: VkInstance,
    name: *const c_char,
) -> PfnVkVoidFunction {
    if name.is_null() || handle.is_null() {
        return None;
    }
    let flags = access(None, |s| {
        s.instance_is(handle).then_some(s.wsi.instance_flags)
    })?;
    physical(unsafe { CStr::from_ptr(name) }.to_bytes(), flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vk_icdNegotiateLoaderICDInterfaceVersion(
    version: *mut u32,
) -> VkResult {
    if version.is_null() {
        return VK_ERROR_INCOMPATIBLE_DRIVER;
    }
    let requested = unsafe { version.read() };
    if requested == 0 {
        return VK_ERROR_INCOMPATIBLE_DRIVER;
    }
    unsafe { version.write(requested.min(1)) };
    VK_SUCCESS
}

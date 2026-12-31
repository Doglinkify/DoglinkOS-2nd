//! Fullscreen display WSI probe: exercise the guest ICD and verify actual scanout pixels.
use core::ptr::{null, null_mut};
use dlos_app_rt::{sys_info, vulkan::*};

use super::{Failure, check};

const BAD: VkResult = VK_ERROR_INITIALIZATION_FAILED;
const MAX_IMAGES: usize = 8;

fn require(stage: &'static str, condition: bool) -> Result<(), Failure> {
    if condition { Ok(()) } else { Err((stage, BAD)) }
}

fn enumeration(stage: &'static str, status: VkResult) -> Result<(), Failure> {
    if status == VK_SUCCESS || status == VK_INCOMPLETE {
        Ok(())
    } else {
        Err((stage, status))
    }
}

struct Resources {
    instance: VkInstance,
    surface: VkSurfaceKHR,
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    old_swapchain: VkSwapchainKHR,
    pool: VkCommandPool,
    buffer: VkCommandBuffer,
    acquire: VkSemaphore,
    render: VkSemaphore,
    fence: VkFence,
    transfer_buffer: VkBuffer,
    transfer_memory: VkDeviceMemory,
}

impl Resources {
    const fn new() -> Self {
        Self {
            instance: null_mut(),
            surface: 0,
            device: null_mut(),
            swapchain: 0,
            old_swapchain: 0,
            pool: 0,
            buffer: null_mut(),
            acquire: 0,
            render: 0,
            fence: 0,
            transfer_buffer: 0,
            transfer_memory: 0,
        }
    }
}

impl Drop for Resources {
    fn drop(&mut self) {
        unsafe {
            if !self.device.is_null() {
                // Even the error path must not free a submitted command buffer early.
                let _ = vkDeviceWaitIdle(self.device);
                if self.buffer != null_mut() {
                    vkFreeCommandBuffers(self.device, self.pool, 1, &self.buffer);
                }
                if self.fence != 0 {
                    vkDestroyFence(self.device, self.fence, null());
                }
                if self.render != 0 {
                    vkDestroySemaphore(self.device, self.render, null());
                }
                if self.acquire != 0 {
                    vkDestroySemaphore(self.device, self.acquire, null());
                }
                if self.pool != 0 {
                    vkDestroyCommandPool(self.device, self.pool, null());
                }
                if self.swapchain != 0 {
                    vkDestroySwapchainKHR(self.device, self.swapchain, null());
                }
                if self.old_swapchain != 0 {
                    vkDestroySwapchainKHR(self.device, self.old_swapchain, null());
                }
                if self.transfer_buffer != 0 {
                    vkDestroyBuffer(self.device, self.transfer_buffer, null());
                }
                if self.transfer_memory != 0 {
                    vkFreeMemory(self.device, self.transfer_memory, null());
                }
                vkDestroyDevice(self.device, null());
            }
            if self.surface != 0 {
                vkDestroySurfaceKHR(self.instance, self.surface, null());
            }
            if !self.instance.is_null() {
                vkDestroyInstance(self.instance, null());
            }
        }
    }
}

pub fn run() -> Result<(), Failure> {
    let mut resources = Resources::new();
    let extensions = [c"VK_KHR_surface".as_ptr(), c"VK_KHR_display".as_ptr()];
    let app = VkApplicationInfo {
        s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
        p_next: null(),
        application_name: c"DoglinkOS display WSI probe".as_ptr(),
        application_version: 1,
        engine_name: null(),
        engine_version: 0,
        api_version: VK_API_VERSION_1_0,
    };
    check("WSI vkCreateInstance", unsafe {
        vkCreateInstance(
            &VkInstanceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
                p_next: null(),
                flags: 0,
                application_info: &app,
                enabled_layer_count: 0,
                enabled_layer_names: null(),
                enabled_extension_count: extensions.len() as u32,
                enabled_extension_names: extensions.as_ptr(),
            },
            null(),
            &mut resources.instance,
        )
    })?;
    run_instance(&mut resources)
}

fn run_instance(r: &mut Resources) -> Result<(), Failure> {
    let mut count = 1;
    let mut physical = null_mut();
    enumeration("WSI physical device", unsafe {
        vkEnumeratePhysicalDevices(r.instance, &mut count, &mut physical)
    })?;
    require("WSI physical device", count == 1 && !physical.is_null())?;

    let mut display_count = 0;
    check("display count", unsafe {
        vkGetPhysicalDeviceDisplayPropertiesKHR(physical, &mut display_count, null_mut())
    })?;
    require("display count", display_count > 0)?;
    let mut display: VkDisplayPropertiesKHR = unsafe { core::mem::zeroed() };
    display_count = 1;
    enumeration("display 0", unsafe {
        vkGetPhysicalDeviceDisplayPropertiesKHR(physical, &mut display_count, &mut display)
    })?;
    require("display 0", display_count == 1 && display.display != 0)?;

    let mut plane_count = 0;
    check("plane count", unsafe {
        vkGetPhysicalDeviceDisplayPlanePropertiesKHR(physical, &mut plane_count, null_mut())
    })?;
    require("plane count", plane_count > 0)?;
    let mut plane: VkDisplayPlanePropertiesKHR = unsafe { core::mem::zeroed() };
    plane_count = 1;
    enumeration("plane 0", unsafe {
        vkGetPhysicalDeviceDisplayPlanePropertiesKHR(physical, &mut plane_count, &mut plane)
    })?;
    require("plane 0", plane_count == 1)?;
    let mut supported_count = 0;
    check("supported displays count", unsafe {
        vkGetDisplayPlaneSupportedDisplaysKHR(physical, 0, &mut supported_count, null_mut())
    })?;
    require("supported displays", supported_count > 0)?;
    let mut supported = 0;
    supported_count = 1;
    enumeration("supported display 0", unsafe {
        vkGetDisplayPlaneSupportedDisplaysKHR(physical, 0, &mut supported_count, &mut supported)
    })?;
    require(
        "plane supports display 0",
        supported_count == 1 && supported == display.display,
    )?;

    let mut mode_count = 0;
    check("display modes count", unsafe {
        vkGetDisplayModePropertiesKHR(physical, display.display, &mut mode_count, null_mut())
    })?;
    require("display modes count", mode_count > 0)?;
    let mut mode: VkDisplayModePropertiesKHR = unsafe { core::mem::zeroed() };
    mode_count = 1;
    enumeration("display mode 0", unsafe {
        vkGetDisplayModePropertiesKHR(physical, display.display, &mut mode_count, &mut mode)
    })?;
    let extent = mode.parameters.visible_region;
    require(
        "native mode",
        mode_count == 1
            && mode.display_mode != 0
            && extent.width > 0
            && extent.height > 0
            && extent == display.physical_resolution,
    )?;
    let mut plane_caps: VkDisplayPlaneCapabilitiesKHR = unsafe { core::mem::zeroed() };
    check("plane capabilities", unsafe {
        vkGetDisplayPlaneCapabilitiesKHR(physical, mode.display_mode, 0, &mut plane_caps)
    })?;
    require(
        "opaque plane",
        plane_caps.supported_alpha & VK_DISPLAY_PLANE_ALPHA_OPAQUE_BIT_KHR != 0,
    )?;
    check("vkCreateDisplayPlaneSurfaceKHR", unsafe {
        vkCreateDisplayPlaneSurfaceKHR(
            r.instance,
            &VkDisplaySurfaceCreateInfoKHR {
                s_type: VK_STRUCTURE_TYPE_DISPLAY_SURFACE_CREATE_INFO_KHR,
                p_next: null(),
                flags: 0,
                display_mode: mode.display_mode,
                plane_index: 0,
                plane_stack_index: plane.current_stack_index,
                transform: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
                global_alpha: 1.0,
                alpha_mode: VK_DISPLAY_PLANE_ALPHA_OPAQUE_BIT_KHR,
                image_extent: extent,
            },
            null(),
            &mut r.surface,
        )
    })?;

    let mut caps = VkSurfaceCapabilitiesKHR::default();
    check("surface capabilities", unsafe {
        vkGetPhysicalDeviceSurfaceCapabilitiesKHR(physical, r.surface, &mut caps)
    })?;
    require(
        "native surface",
        caps.current_extent == extent
            && caps.min_image_count <= 2
            && (caps.max_image_count == 0 || caps.max_image_count >= 2)
            && caps.max_image_array_layers >= 1
            && caps.supported_usage_flags & VK_IMAGE_USAGE_TRANSFER_DST_BIT != 0
            && caps.supported_composite_alpha & VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR != 0,
    )?;
    let mut format_count = 0;
    check("surface formats count", unsafe {
        vkGetPhysicalDeviceSurfaceFormatsKHR(physical, r.surface, &mut format_count, null_mut())
    })?;
    require("surface formats count", format_count > 0)?;
    let mut format = VkSurfaceFormatKHR::default();
    format_count = 1;
    enumeration("surface format 0", unsafe {
        vkGetPhysicalDeviceSurfaceFormatsKHR(physical, r.surface, &mut format_count, &mut format)
    })?;
    require(
        "native BGRA8 SRGB",
        format_count == 1
            && format.format == VK_FORMAT_B8G8R8A8_UNORM
            && format.color_space == VK_COLOR_SPACE_SRGB_NONLINEAR_KHR,
    )?;
    let mut present_count = 0;
    check("present modes count", unsafe {
        vkGetPhysicalDeviceSurfacePresentModesKHR(
            physical,
            r.surface,
            &mut present_count,
            null_mut(),
        )
    })?;
    require("present modes count", present_count > 0)?;
    let mut present_mode = 0;
    present_count = 1;
    enumeration("present mode 0", unsafe {
        vkGetPhysicalDeviceSurfacePresentModesKHR(
            physical,
            r.surface,
            &mut present_count,
            &mut present_mode,
        )
    })?;
    require(
        "FIFO present",
        present_count == 1 && present_mode == VK_PRESENT_MODE_FIFO_KHR,
    )?;

    let mut family_count = 0;
    unsafe { vkGetPhysicalDeviceQueueFamilyProperties(physical, &mut family_count, null_mut()) };
    require(
        "graphics queue count",
        family_count > 0 && family_count <= 16,
    )?;
    let mut families = [VkQueueFamilyProperties::default(); 16];
    unsafe {
        vkGetPhysicalDeviceQueueFamilyProperties(physical, &mut family_count, families.as_mut_ptr())
    };
    let family = families[..family_count as usize]
        .iter()
        .enumerate()
        .find(|(_, f)| f.queue_count > 0 && f.queue_flags & 1 != 0)
        .map(|(i, _)| i as u32)
        .ok_or(("graphics queue", BAD))?;
    let mut supported = 0;
    check("surface present support", unsafe {
        vkGetPhysicalDeviceSurfaceSupportKHR(physical, family, r.surface, &mut supported)
    })?;
    require("graphics queue present support", supported != 0)?;
    let priority = 1.0f32;
    let queue_info = VkDeviceQueueCreateInfo {
        s_type: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
        p_next: null(),
        flags: 0,
        queue_family_index: family,
        queue_count: 1,
        queue_priorities: &priority,
    };
    let swapchain_ext = c"VK_KHR_swapchain".as_ptr();
    check("WSI vkCreateDevice", unsafe {
        vkCreateDevice(
            physical,
            &VkDeviceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
                p_next: null(),
                flags: 0,
                queue_create_info_count: 1,
                queue_create_infos: &queue_info,
                enabled_layer_count: 0,
                enabled_layer_names: null(),
                enabled_extension_count: 1,
                enabled_extension_names: &swapchain_ext,
                enabled_features: null(),
            },
            null(),
            &mut r.device,
        )
    })?;
    require("swapchain device dispatch", unsafe {
        vkGetDeviceProcAddr(r.device, c"vkCreateSwapchainKHR".as_ptr()).is_some()
    })?;
    let mut queue = null_mut();
    unsafe { vkGetDeviceQueue(r.device, family, 0, &mut queue) };
    require("WSI graphics queue", !queue.is_null())?;

    let swapchain_info = VkSwapchainCreateInfoKHR {
        s_type: VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR,
        p_next: null(),
        flags: 0,
        surface: r.surface,
        min_image_count: 2,
        image_format: VK_FORMAT_B8G8R8A8_UNORM,
        image_color_space: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR,
        image_extent: extent,
        image_array_layers: 1,
        image_usage: VK_IMAGE_USAGE_TRANSFER_DST_BIT,
        image_sharing_mode: VK_SHARING_MODE_EXCLUSIVE,
        queue_family_index_count: 0,
        queue_family_indices: null(),
        pre_transform: caps.current_transform,
        composite_alpha: VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
        present_mode: VK_PRESENT_MODE_FIFO_KHR,
        clipped: 1,
        old_swapchain: 0,
    };
    check("vkCreateSwapchainKHR", unsafe {
        vkCreateSwapchainKHR(r.device, &swapchain_info, null(), &mut r.swapchain)
    })?;
    check("vkCreateCommandPool", unsafe {
        vkCreateCommandPool(
            r.device,
            &VkCommandPoolCreateInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
                p_next: null(),
                flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
                queue_family_index: family,
            },
            null(),
            &mut r.pool,
        )
    })?;
    check("vkAllocateCommandBuffers", unsafe {
        vkAllocateCommandBuffers(
            r.device,
            &VkCommandBufferAllocateInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                p_next: null(),
                command_pool: r.pool,
                level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
                command_buffer_count: 1,
            },
            &mut r.buffer,
        )
    })?;
    check("vkCreateSemaphore acquire", unsafe {
        vkCreateSemaphore(
            r.device,
            &VkSemaphoreCreateInfo {
                s_type: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
                p_next: null(),
                flags: 0,
            },
            null(),
            &mut r.acquire,
        )
    })?;
    check("vkCreateSemaphore render", unsafe {
        vkCreateSemaphore(
            r.device,
            &VkSemaphoreCreateInfo {
                s_type: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
                p_next: null(),
                flags: 0,
            },
            null(),
            &mut r.render,
        )
    })?;
    check("vkCreateFence acquire", unsafe {
        vkCreateFence(
            r.device,
            &VkFenceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
                p_next: null(),
                flags: 0,
            },
            null(),
            &mut r.fence,
        )
    })?;
    prepare_transfer_buffer(r, physical, extent)?;

    let first = frame(r, queue, extent, [1.0, 0.0, 0.0, 1.0], 0xff0000)?;
    let second = frame(r, queue, extent, [0.0, 1.0, 0.0, 1.0], 0x00ff00)?;
    require("different acquired swapchain images", first != second)?;

    // Recreate against a live old swapchain, then actually present through the replacement.
    let mut new_info = swapchain_info;
    new_info.old_swapchain = r.swapchain;
    let mut replacement = 0;
    check("swapchain recreation", unsafe {
        vkCreateSwapchainKHR(r.device, &new_info, null(), &mut replacement)
    })?;
    r.old_swapchain = r.swapchain;
    r.swapchain = replacement;
    let mut retired_index = u32::MAX;
    require(
        "old swapchain is retired",
        unsafe {
            vkAcquireNextImageKHR(
                r.device,
                r.old_swapchain,
                0,
                r.acquire,
                0,
                &mut retired_index,
            ) == VK_ERROR_OUT_OF_DATE_KHR
        } && retired_index == u32::MAX,
    )?;
    frame(r, queue, extent, [0.0, 0.0, 1.0, 1.0], 0x0000ff)?;
    Ok(())
}

fn prepare_transfer_buffer(
    resources: &mut Resources,
    physical: VkPhysicalDevice,
    extent: VkExtent2D,
) -> Result<(), Failure> {
    let size = u64::from(extent.width) * u64::from(extent.height) * 8;
    let info = VkBufferCreateInfo {
        s_type: VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
        p_next: null(),
        flags: 0,
        size,
        usage: VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT,
        sharing_mode: VK_SHARING_MODE_EXCLUSIVE,
        queue_family_index_count: 0,
        queue_family_indices: null(),
    };
    check("vkCreateBuffer transfer", unsafe {
        vkCreateBuffer(
            resources.device,
            &info,
            null(),
            &mut resources.transfer_buffer,
        )
    })?;
    let mut requirements = VkMemoryRequirements::default();
    unsafe {
        vkGetBufferMemoryRequirements(
            resources.device,
            resources.transfer_buffer,
            &mut requirements,
        )
    };
    require(
        "buffer memory requirements",
        requirements.size >= size && requirements.memory_type_bits != 0,
    )?;
    let mut properties: VkPhysicalDeviceMemoryProperties = unsafe { core::mem::zeroed() };
    unsafe { vkGetPhysicalDeviceMemoryProperties(physical, &mut properties) };
    require(
        "memory properties",
        (1..=32).contains(&properties.memory_type_count),
    )?;
    let memory_type = properties.memory_types[..properties.memory_type_count as usize]
        .iter()
        .position(|ty| ty.property_flags & 1 != 0)
        .filter(|i| requirements.memory_type_bits & (1 << i) != 0)
        .ok_or(("device-local transfer memory", VK_ERROR_FEATURE_NOT_PRESENT))?
        as u32;
    check("vkAllocateMemory transfer", unsafe {
        vkAllocateMemory(
            resources.device,
            &VkMemoryAllocateInfo {
                s_type: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                p_next: null(),
                allocation_size: requirements.size,
                memory_type_index: memory_type,
            },
            null(),
            &mut resources.transfer_memory,
        )
    })?;
    check("vkBindBufferMemory transfer", unsafe {
        vkBindBufferMemory(
            resources.device,
            resources.transfer_buffer,
            resources.transfer_memory,
            0,
        )
    })
}

fn images(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
) -> Result<([VkImage; MAX_IMAGES], u32), Failure> {
    let mut count = 0;
    check("swapchain image count", unsafe {
        vkGetSwapchainImagesKHR(device, swapchain, &mut count, null_mut())
    })?;
    require(
        "at least two bounded swapchain images",
        (2..=MAX_IMAGES as u32).contains(&count),
    )?;
    let mut images = [0; MAX_IMAGES];
    check("swapchain images", unsafe {
        vkGetSwapchainImagesKHR(device, swapchain, &mut count, images.as_mut_ptr())
    })?;
    require(
        "swapchain images",
        (2..=MAX_IMAGES as u32).contains(&count)
            && images[..count as usize].iter().all(|image| *image != 0),
    )?;
    Ok((images, count))
}

fn frame(
    r: &Resources,
    queue: VkQueue,
    extent: VkExtent2D,
    color: [f32; 4],
    rgb: u32,
) -> Result<u32, Failure> {
    let (images, count) = images(r.device, r.swapchain)?;
    let mut index = u32::MAX;
    check("vkAcquireNextImageKHR", unsafe {
        vkAcquireNextImageKHR(
            r.device,
            r.swapchain,
            u64::MAX,
            r.acquire,
            r.fence,
            &mut index,
        )
    })?;
    require("acquired image index", index < count)?;
    check("vkWaitForFences acquire", unsafe {
        vkWaitForFences(r.device, 1, &r.fence, 1, u64::MAX)
    })?;
    check("vkResetFences acquire", unsafe {
        vkResetFences(r.device, 1, &r.fence)
    })?;
    check("vkResetCommandBuffer", unsafe {
        vkResetCommandBuffer(r.buffer, 0)
    })?;
    check("vkBeginCommandBuffer WSI", unsafe {
        vkBeginCommandBuffer(
            r.buffer,
            &VkCommandBufferBeginInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                p_next: null(),
                flags: 0,
                inheritance_info: null(),
            },
        )
    })?;
    let image = images[index as usize];
    let range = VkImageSubresourceRange {
        aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    };
    let mut barrier = VkImageMemoryBarrier {
        s_type: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
        p_next: null(),
        src_access_mask: 0,
        dst_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
        old_layout: VK_IMAGE_LAYOUT_UNDEFINED,
        new_layout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        src_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
        dst_queue_family_index: VK_QUEUE_FAMILY_IGNORED,
        image,
        subresource_range: range,
    };
    unsafe {
        vkCmdPipelineBarrier(
            r.buffer,
            VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
            VK_PIPELINE_STAGE_TRANSFER_BIT,
            0,
            0,
            null(),
            0,
            null(),
            1,
            &barrier,
        );
        if rgb == 0x0000ff {
            let image_bytes = u64::from(extent.width) * u64::from(extent.height) * 4;
            vkCmdFillBuffer(r.buffer, r.transfer_buffer, 0, image_bytes, 0xff0000ff);
            let source_barrier = VkMemoryBarrier {
                s_type: VK_STRUCTURE_TYPE_MEMORY_BARRIER,
                p_next: null(),
                src_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                dst_access_mask: VK_ACCESS_TRANSFER_READ_BIT,
            };
            vkCmdPipelineBarrier(
                r.buffer,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                0,
                1,
                &source_barrier as *const _ as *const core::ffi::c_void,
                0,
                null(),
                0,
                null(),
            );
            let copy = VkBufferCopy {
                src_offset: 0,
                dst_offset: image_bytes,
                size: image_bytes,
            };
            vkCmdCopyBuffer(r.buffer, r.transfer_buffer, r.transfer_buffer, 1, &copy);
            let destination_barrier = VkMemoryBarrier {
                src_access_mask: VK_ACCESS_TRANSFER_WRITE_BIT,
                dst_access_mask: VK_ACCESS_TRANSFER_READ_BIT,
                ..source_barrier
            };
            vkCmdPipelineBarrier(
                r.buffer,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                VK_PIPELINE_STAGE_TRANSFER_BIT,
                0,
                1,
                &destination_barrier as *const _ as *const core::ffi::c_void,
                0,
                null(),
                0,
                null(),
            );
            let image_copy = VkBufferImageCopy {
                buffer_offset: image_bytes,
                buffer_row_length: 0,
                buffer_image_height: 0,
                image_subresource: VkImageSubresourceLayers {
                    aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                image_offset: VkOffset3D::default(),
                image_extent: VkExtent3D {
                    width: extent.width,
                    height: extent.height,
                    depth: 1,
                },
            };
            vkCmdCopyBufferToImage(
                r.buffer,
                r.transfer_buffer,
                image,
                VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                1,
                &image_copy,
            );
        } else {
            vkCmdClearColorImage(
                r.buffer,
                image,
                VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                &VkClearColorValue { float32: color },
                1,
                &range,
            );
        }
        barrier.src_access_mask = VK_ACCESS_TRANSFER_WRITE_BIT;
        barrier.dst_access_mask = 0;
        barrier.old_layout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
        barrier.new_layout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
        vkCmdPipelineBarrier(
            r.buffer,
            VK_PIPELINE_STAGE_TRANSFER_BIT,
            VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
            0,
            0,
            null(),
            0,
            null(),
            1,
            &barrier,
        );
    }
    check("vkEndCommandBuffer WSI", unsafe {
        vkEndCommandBuffer(r.buffer)
    })?;
    let wait_stage = VK_PIPELINE_STAGE_TRANSFER_BIT;
    check("WSI vkQueueSubmit", unsafe {
        vkQueueSubmit(
            queue,
            1,
            &VkSubmitInfo {
                s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
                p_next: null(),
                wait_semaphore_count: 1,
                wait_semaphores: &r.acquire,
                wait_dst_stage_mask: &wait_stage,
                command_buffer_count: 1,
                command_buffers: &r.buffer,
                signal_semaphore_count: 1,
                signal_semaphores: &r.render,
            },
            0,
        )
    })?;
    let mut present_result = VK_NOT_READY;
    check("vkQueuePresentKHR", unsafe {
        vkQueuePresentKHR(
            queue,
            &VkPresentInfoKHR {
                s_type: VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
                p_next: null(),
                wait_semaphore_count: 1,
                wait_semaphores: &r.render,
                swapchain_count: 1,
                swapchains: &r.swapchain,
                image_indices: &index,
                results: &mut present_result,
            },
        )
    })?;
    check("per-swapchain present result", present_result)?;
    check("WSI vkQueueWaitIdle", unsafe { vkQueueWaitIdle(queue) })?;
    check_pixels(extent, rgb)?;
    Ok(index)
}

fn check_pixels(extent: VkExtent2D, rgb: u32) -> Result<(), Failure> {
    let (width, height, base, pitch) = (
        sys_info(6).unwrap_or(0),
        sys_info(7).unwrap_or(0),
        sys_info(8).unwrap_or(0),
        sys_info(9).unwrap_or(0),
    );
    require(
        "native framebuffer dimensions",
        width == extent.width as usize
            && height == extent.height as usize
            && base != 0
            && pitch >= width * 4
            && pitch % 4 == 0,
    )?;
    for (x, y) in [
        (0, 0),
        (width / 2, height / 2),
        (width - 1, height - 1),
        (width / 4, height / 3),
    ] {
        let pixel = unsafe { ((base + y * pitch + x * 4) as *const u32).read_volatile() };
        require("presented framebuffer RGB", pixel & 0x00ff_ffff == rgb)?;
    }
    Ok(())
}

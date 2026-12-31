#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use dlos_app_rt::{println, sys_exit, vulkan::*};

mod present;

type Failure = (&'static str, VkResult);

fn check(stage: &'static str, result: VkResult) -> Result<(), Failure> {
    if result == VK_SUCCESS {
        Ok(())
    } else {
        Err((stage, result))
    }
}

fn probe() -> Result<(u32, u64, u64), Failure> {
    let mut version = 5;
    check("ICD negotiation", unsafe {
        vk_icdNegotiateLoaderICDInterfaceVersion(&mut version)
    })?;
    if version != 1 {
        return Err(("ICD negotiation", VK_ERROR_INCOMPATIBLE_DRIVER));
    }
    let create = unsafe { vk_icdGetInstanceProcAddr(null_mut(), c"vkCreateInstance".as_ptr()) }
        .ok_or(("global dispatch", VK_ERROR_INITIALIZATION_FAILED))?;
    let create: unsafe extern "system" fn(
        *const VkInstanceCreateInfo,
        *const VkAllocationCallbacks,
        *mut VkInstance,
    ) -> VkResult = unsafe { core::mem::transmute(create) };
    let app = VkApplicationInfo {
        s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
        p_next: null(),
        application_name: c"DoglinkOS Vulkan probe".as_ptr(),
        application_version: 1,
        engine_name: null(),
        engine_version: 0,
        api_version: VK_API_VERSION_1_0,
    };
    let mut instance = null_mut();
    check("vkCreateInstance", unsafe {
        create(
            &VkInstanceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
                p_next: null(),
                flags: 0,
                application_info: &app,
                enabled_layer_count: 0,
                enabled_layer_names: null(),
                enabled_extension_count: 0,
                enabled_extension_names: null(),
            },
            null(),
            &mut instance,
        )
    })?;
    let result = run(instance);
    unsafe { vkDestroyInstance(instance, null()) };
    result
}

fn run(instance: VkInstance) -> Result<(u32, u64, u64), Failure> {
    let mut total = 0;
    check("physical-device count", unsafe {
        vkEnumeratePhysicalDevices(instance, &mut total, null_mut())
    })?;
    if total == 0 {
        return Err(("no physical device", VK_ERROR_INITIALIZATION_FAILED));
    }
    let mut zero = 0;
    let mut physical = null_mut();
    if unsafe { vkEnumeratePhysicalDevices(instance, &mut zero, &mut physical) } != VK_INCOMPLETE {
        return Err(("physical-device truncation", VK_ERROR_INITIALIZATION_FAILED));
    }
    let mut one = 1;
    let result = unsafe { vkEnumeratePhysicalDevices(instance, &mut one, &mut physical) };
    if result != VK_SUCCESS && result != VK_INCOMPLETE {
        return Err(("physical devices", result));
    }
    if physical.is_null() || one != 1 {
        return Err(("physical device handle", VK_ERROR_INITIALIZATION_FAILED));
    }

    let get_families = unsafe {
        vk_icdGetPhysicalDeviceProcAddr(
            instance,
            c"vkGetPhysicalDeviceQueueFamilyProperties".as_ptr(),
        )
    }
    .ok_or(("physical-device dispatch", VK_ERROR_INITIALIZATION_FAILED))?;
    let get_families: unsafe extern "system" fn(
        VkPhysicalDevice,
        *mut u32,
        *mut VkQueueFamilyProperties,
    ) = unsafe { core::mem::transmute(get_families) };
    let mut families = [VkQueueFamilyProperties::default(); 16];
    let mut count = families.len() as u32;
    unsafe { get_families(physical, &mut count, families.as_mut_ptr()) };
    let family = families[..count as usize]
        .iter()
        .position(|f| f.queue_count != 0 && f.timestamp_valid_bits != 0)
        .ok_or(("no timestamp-capable queue", VK_ERROR_FEATURE_NOT_PRESENT))?
        as u32;
    let priority = 1.0f32;
    let queue_info = VkDeviceQueueCreateInfo {
        s_type: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
        p_next: null(),
        flags: 0,
        queue_family_index: family,
        queue_count: 1,
        queue_priorities: &priority,
    };
    let mut device = null_mut();
    let mut info = VkDeviceCreateInfo {
        s_type: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
        p_next: null(),
        flags: 0,
        queue_create_info_count: 1,
        queue_create_infos: &queue_info,
        enabled_layer_count: 0,
        enabled_layer_names: null(),
        enabled_extension_count: 0,
        enabled_extension_names: null(),
        enabled_features: null(),
    };
    let unsupported = c"VK_DLOS_not_supported".as_ptr();
    info.enabled_extension_count = 1;
    info.enabled_extension_names = &unsupported;
    if unsafe { vkCreateDevice(physical, &info, null(), &mut device) }
        != VK_ERROR_EXTENSION_NOT_PRESENT
    {
        return Err((
            "unsupported VK_DLOS_not_supported was not rejected",
            VK_ERROR_INITIALIZATION_FAILED,
        ));
    }
    info.enabled_extension_count = 0;
    info.enabled_extension_names = null();
    check("vkCreateDevice", unsafe {
        vkCreateDevice(physical, &info, null(), &mut device)
    })?;
    let result = submit(device, family);
    unsafe { vkDestroyDevice(device, null()) };
    let [begin, end] = result?;
    Ok((total, begin, end))
}

fn submit(device: VkDevice, family: u32) -> Result<[u64; 2], Failure> {
    if unsafe { vkGetDeviceProcAddr(device, c"vkCreateSwapchainKHR".as_ptr()) }.is_some() {
        return Err((
            "unexpected swapchain entry point",
            VK_ERROR_INITIALIZATION_FAILED,
        ));
    }
    let submit = unsafe { vkGetDeviceProcAddr(device, c"vkQueueSubmit".as_ptr()) }
        .ok_or(("device dispatch", VK_ERROR_INITIALIZATION_FAILED))?;
    let submit: unsafe extern "system" fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult =
        unsafe { core::mem::transmute(submit) };
    let mut queue = null_mut();
    unsafe { vkGetDeviceQueue(device, family, 0, &mut queue) };
    if queue.is_null() {
        return Err(("vkGetDeviceQueue", VK_ERROR_INITIALIZATION_FAILED));
    }
    let mut command_pool = 0;
    check("vkCreateCommandPool", unsafe {
        vkCreateCommandPool(
            device,
            &VkCommandPoolCreateInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
                p_next: null(),
                flags: 0,
                queue_family_index: family,
            },
            null(),
            &mut command_pool,
        )
    })?;
    let mut query_pool = 0;
    check("vkCreateQueryPool", unsafe {
        vkCreateQueryPool(
            device,
            &VkQueryPoolCreateInfo {
                s_type: VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO,
                p_next: null(),
                flags: 0,
                query_type: VK_QUERY_TYPE_TIMESTAMP,
                query_count: 2,
                pipeline_statistics: 0,
            },
            null(),
            &mut query_pool,
        )
    })?;
    let mut buffer = null_mut();
    check("vkAllocateCommandBuffers", unsafe {
        vkAllocateCommandBuffers(
            device,
            &VkCommandBufferAllocateInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                p_next: null(),
                command_pool,
                level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
                command_buffer_count: 1,
            },
            &mut buffer,
        )
    })?;
    check("vkBeginCommandBuffer", unsafe {
        vkBeginCommandBuffer(
            buffer,
            &VkCommandBufferBeginInfo {
                s_type: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                p_next: null(),
                flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
                inheritance_info: null(),
            },
        )
    })?;
    unsafe {
        vkCmdResetQueryPool(buffer, query_pool, 0, 2);
        vkCmdWriteTimestamp(buffer, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, query_pool, 0);
        vkCmdWriteTimestamp(buffer, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, query_pool, 1);
    }
    check("vkEndCommandBuffer", unsafe { vkEndCommandBuffer(buffer) })?;
    check("vkQueueSubmit", unsafe {
        submit(
            queue,
            1,
            &VkSubmitInfo {
                s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
                p_next: null(),
                wait_semaphore_count: 0,
                wait_semaphores: null(),
                wait_dst_stage_mask: null(),
                command_buffer_count: 1,
                command_buffers: &buffer,
                signal_semaphore_count: 0,
                signal_semaphores: null(),
            },
            0,
        )
    })?;
    check("vkQueueWaitIdle", unsafe { vkQueueWaitIdle(queue) })?;
    let mut timestamps = [0; 2];
    check("vkGetQueryPoolResults", unsafe {
        vkGetQueryPoolResults(
            device,
            query_pool,
            0,
            2,
            core::mem::size_of_val(&timestamps),
            timestamps.as_mut_ptr().cast(),
            8,
            VK_QUERY_RESULT_64_BIT,
        )
    })?;
    unsafe {
        vkFreeCommandBuffers(device, command_pool, 1, &buffer);
        vkDestroyQueryPool(device, query_pool, null());
        vkDestroyCommandPool(device, command_pool, null());
    }
    if timestamps[0] == 0 || timestamps[0] > timestamps[1] {
        return Err(("GPU timestamps", VK_ERROR_DEVICE_LOST));
    }
    Ok(timestamps)
}

#[unsafe(no_mangle)]
extern "C" fn _start() -> ! {
    println!("vulkan-probe: testing the static Venus ICD");
    match probe() {
        Ok((devices, begin, end)) => {
            println!(
                "vulkan-probe: GPU timestamp readback passed ({devices} physical device(s), {begin} .. {end})"
            );
            match present::run() {
                Ok(()) => println!("vulkan-probe: swapchain presentation passed"),
                Err((stage, status)) => println!("vulkan-probe: FAILED at {stage} ({status})"),
            }
        }
        Err(("vkCreateInstance", VK_ERROR_INCOMPATIBLE_DRIVER)) => {
            println!("vulkan-probe: /dev/venus unavailable")
        }
        Err((stage, status)) => println!("vulkan-probe: FAILED at {stage} ({status})"),
    }
    sys_exit()
}

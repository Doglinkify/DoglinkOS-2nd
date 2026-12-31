//! Vulkan C ABI types needed by the bounded DoglinkOS Venus ICD.

use core::ffi::c_void;

pub type VkResult = i32;
pub type VkDeviceSize = u64;
pub type VkBuffer = u64;
pub type VkDeviceMemory = u64;
pub type VkFlags = u32;
pub type VkInstance = *mut Dispatch;
pub type VkPhysicalDevice = *mut Dispatch;
pub type VkDevice = *mut Dispatch;
pub type VkQueue = *mut Dispatch;
pub type VkCommandBuffer = *mut Dispatch;
pub type VkCommandPool = u64;
pub type VkQueryPool = u64;
pub type VkFence = u64;
pub type VkSemaphore = u64;
pub type VkAllocationCallbacks = c_void;
pub type PfnVkVoidFunction = Option<unsafe extern "system" fn()>;

pub const VK_API_VERSION_1_0: u32 = 1 << 22;
pub const VK_SUCCESS: VkResult = 0;
pub const VK_NOT_READY: VkResult = 1;
pub const VK_TIMEOUT: VkResult = 2;
pub const VK_INCOMPLETE: VkResult = 5;
pub const VK_ERROR_INITIALIZATION_FAILED: VkResult = -3;
pub const VK_ERROR_DEVICE_LOST: VkResult = -4;
pub const VK_ERROR_LAYER_NOT_PRESENT: VkResult = -6;
pub const VK_ERROR_EXTENSION_NOT_PRESENT: VkResult = -7;
pub const VK_ERROR_FEATURE_NOT_PRESENT: VkResult = -8;
pub const VK_ERROR_INCOMPATIBLE_DRIVER: VkResult = -9;
pub const VK_ERROR_TOO_MANY_OBJECTS: VkResult = -10;
pub const VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
pub const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
pub const VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
pub const VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO: u32 = 3;
pub const VK_STRUCTURE_TYPE_SUBMIT_INFO: u32 = 4;
pub const VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO: u32 = 11;
pub const VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO: u32 = 39;
pub const VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: u32 = 40;
pub const VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: u32 = 42;
pub const VK_COMMAND_BUFFER_LEVEL_PRIMARY: u32 = 0;
pub const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 1;
pub const VK_QUERY_TYPE_TIMESTAMP: u32 = 2;
pub const VK_QUERY_RESULT_64_BIT: u32 = 1;
pub const VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT: u32 = 1;
pub const VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT: u32 = 0x2000;

#[repr(C)]
pub struct Dispatch {
    pub(super) loader_magic: usize,
}

impl Dispatch {
    pub(super) const fn new() -> Self {
        Self {
            loader_magic: 0x01cd_c0de,
        }
    }
}

#[repr(C)]
pub struct VkApplicationInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub application_name: *const core::ffi::c_char,
    pub application_version: u32,
    pub engine_name: *const core::ffi::c_char,
    pub engine_version: u32,
    pub api_version: u32,
}

#[repr(C)]
pub struct VkInstanceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub application_info: *const VkApplicationInfo,
    pub enabled_layer_count: u32,
    pub enabled_layer_names: *const *const core::ffi::c_char,
    pub enabled_extension_count: u32,
    pub enabled_extension_names: *const *const core::ffi::c_char,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct VkExtent3D {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkQueueFamilyProperties {
    pub queue_flags: VkFlags,
    pub queue_count: u32,
    pub timestamp_valid_bits: u32,
    pub min_image_transfer_granularity: VkExtent3D,
}

#[repr(C)]
pub struct VkDeviceQueueCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub queue_family_index: u32,
    pub queue_count: u32,
    pub queue_priorities: *const f32,
}

#[repr(C)]
pub struct VkDeviceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub queue_create_info_count: u32,
    pub queue_create_infos: *const VkDeviceQueueCreateInfo,
    pub enabled_layer_count: u32,
    pub enabled_layer_names: *const *const core::ffi::c_char,
    pub enabled_extension_count: u32,
    pub enabled_extension_names: *const *const core::ffi::c_char,
    pub enabled_features: *const c_void,
}

#[repr(C)]
pub struct VkCommandPoolCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub queue_family_index: u32,
}

#[repr(C)]
pub struct VkCommandBufferAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub command_pool: VkCommandPool,
    pub level: u32,
    pub command_buffer_count: u32,
}

#[repr(C)]
pub struct VkCommandBufferBeginInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub inheritance_info: *const c_void,
}

#[repr(C)]
pub struct VkQueryPoolCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub query_type: u32,
    pub query_count: u32,
    pub pipeline_statistics: VkFlags,
}

#[repr(C)]
pub struct VkSubmitInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub wait_semaphore_count: u32,
    pub wait_semaphores: *const VkSemaphore,
    pub wait_dst_stage_mask: *const VkFlags,
    pub command_buffer_count: u32,
    pub command_buffers: *const VkCommandBuffer,
    pub signal_semaphore_count: u32,
    pub signal_semaphores: *const VkSemaphore,
}

#[repr(C)]
pub struct VkExtensionProperties {
    pub extension_name: [core::ffi::c_char; 256],
    pub spec_version: u32,
}

#[repr(C)]
pub struct VkLayerProperties {
    pub layer_name: [core::ffi::c_char; 256],
    pub spec_version: u32,
    pub implementation_version: u32,
    pub description: [core::ffi::c_char; 256],
}

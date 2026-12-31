use core::ffi::{c_char, c_void};

use super::super::{VkFlags, VkResult, VkSemaphore};

pub type VkDisplayKHR = u64;
pub type VkDisplayModeKHR = u64;
pub type VkSurfaceKHR = u64;
pub type VkSwapchainKHR = u64;
pub type VkImage = u64;
pub type VkBool32 = u32;

pub const VK_ERROR_SURFACE_LOST_KHR: VkResult = -1_000_000_000;
pub const VK_ERROR_NATIVE_WINDOW_IN_USE_KHR: VkResult = -1_000_000_001;
pub const VK_ERROR_OUT_OF_DATE_KHR: VkResult = -1_000_001_004;
pub const VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO: u32 = 12;
pub const VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO: u32 = 5;
pub const VK_STRUCTURE_TYPE_MEMORY_BARRIER: u32 = 46;
pub const VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: u32 = 45;
pub const VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER: u32 = 44;
pub const VK_BUFFER_USAGE_TRANSFER_SRC_BIT: u32 = 1;
pub const VK_BUFFER_USAGE_TRANSFER_DST_BIT: u32 = 2;
pub const VK_STRUCTURE_TYPE_DISPLAY_MODE_CREATE_INFO_KHR: u32 = 1_000_002_000;
pub const VK_STRUCTURE_TYPE_DISPLAY_SURFACE_CREATE_INFO_KHR: u32 = 1_000_002_001;
pub const VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR: u32 = 1_000_001_000;
pub const VK_STRUCTURE_TYPE_PRESENT_INFO_KHR: u32 = 1_000_001_001;
pub const VK_IMAGE_LAYOUT_PRESENT_SRC_KHR: u32 = 1_000_001_002;
pub const VK_IMAGE_LAYOUT_UNDEFINED: u32 = 0;
pub const VK_IMAGE_LAYOUT_GENERAL: u32 = 1;
pub const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: u32 = 7;
pub const VK_FORMAT_B8G8R8A8_UNORM: u32 = 44;
pub const VK_COLOR_SPACE_SRGB_NONLINEAR_KHR: u32 = 0;
pub const VK_PRESENT_MODE_FIFO_KHR: u32 = 2;
pub const VK_SHARING_MODE_EXCLUSIVE: u32 = 0;
pub const VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR: u32 = 1;
pub const VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 1;
pub const VK_DISPLAY_PLANE_ALPHA_OPAQUE_BIT_KHR: u32 = 1;
pub const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 2;
pub const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 1;
pub const VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;
pub const VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
pub const VK_ACCESS_TRANSFER_READ_BIT: u32 = 0x800;
pub const VK_QUEUE_FAMILY_IGNORED: u32 = u32::MAX;
pub const VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct VkExtent2D {
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkOffset2D {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDisplayPropertiesKHR {
    pub display: VkDisplayKHR,
    pub display_name: *const c_char,
    pub physical_dimensions: VkExtent2D,
    pub physical_resolution: VkExtent2D,
    pub supported_transforms: VkFlags,
    pub plane_reorder_possible: VkBool32,
    pub persistent_content: VkBool32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDisplayPlanePropertiesKHR {
    pub current_display: VkDisplayKHR,
    pub current_stack_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VkDisplayModeParametersKHR {
    pub visible_region: VkExtent2D,
    pub refresh_rate: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDisplayModePropertiesKHR {
    pub display_mode: VkDisplayModeKHR,
    pub parameters: VkDisplayModeParametersKHR,
}

#[repr(C)]
pub struct VkDisplayModeCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub parameters: VkDisplayModeParametersKHR,
}

#[repr(C)]
pub struct VkDisplayPlaneCapabilitiesKHR {
    pub supported_alpha: VkFlags,
    pub min_src_position: VkOffset2D,
    pub max_src_position: VkOffset2D,
    pub min_src_extent: VkExtent2D,
    pub max_src_extent: VkExtent2D,
    pub min_dst_position: VkOffset2D,
    pub max_dst_position: VkOffset2D,
    pub min_dst_extent: VkExtent2D,
    pub max_dst_extent: VkExtent2D,
}

#[repr(C)]
pub struct VkDisplaySurfaceCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub display_mode: VkDisplayModeKHR,
    pub plane_index: u32,
    pub plane_stack_index: u32,
    pub transform: u32,
    pub global_alpha: f32,
    pub alpha_mode: u32,
    pub image_extent: VkExtent2D,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkSurfaceCapabilitiesKHR {
    pub min_image_count: u32,
    pub max_image_count: u32,
    pub current_extent: VkExtent2D,
    pub min_image_extent: VkExtent2D,
    pub max_image_extent: VkExtent2D,
    pub max_image_array_layers: u32,
    pub supported_transforms: VkFlags,
    pub current_transform: u32,
    pub supported_composite_alpha: VkFlags,
    pub supported_usage_flags: VkFlags,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkSurfaceFormatKHR {
    pub format: u32,
    pub color_space: u32,
}

#[repr(C)]
pub struct VkSwapchainCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub surface: VkSurfaceKHR,
    pub min_image_count: u32,
    pub image_format: u32,
    pub image_color_space: u32,
    pub image_extent: VkExtent2D,
    pub image_array_layers: u32,
    pub image_usage: VkFlags,
    pub image_sharing_mode: u32,
    pub queue_family_index_count: u32,
    pub queue_family_indices: *const u32,
    pub pre_transform: u32,
    pub composite_alpha: u32,
    pub present_mode: u32,
    pub clipped: VkBool32,
    pub old_swapchain: VkSwapchainKHR,
}

#[repr(C)]
pub struct VkPresentInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub wait_semaphore_count: u32,
    pub wait_semaphores: *const VkSemaphore,
    pub swapchain_count: u32,
    pub swapchains: *const VkSwapchainKHR,
    pub image_indices: *const u32,
    pub results: *mut VkResult,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSubresourceRange {
    pub aspect_mask: VkFlags,
    pub base_mip_level: u32,
    pub level_count: u32,
    pub base_array_layer: u32,
    pub layer_count: u32,
}

impl VkImageSubresourceRange {
    pub(super) fn entire_color(self) -> bool {
        self.aspect_mask == VK_IMAGE_ASPECT_COLOR_BIT
            && self.base_mip_level == 0
            && matches!(self.level_count, 1 | u32::MAX)
            && self.base_array_layer == 0
            && matches!(self.layer_count, 1 | u32::MAX)
    }
}

#[repr(C)]
pub struct VkImageMemoryBarrier {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub src_access_mask: VkFlags,
    pub dst_access_mask: VkFlags,
    pub old_layout: u32,
    pub new_layout: u32,
    pub src_queue_family_index: u32,
    pub dst_queue_family_index: u32,
    pub image: VkImage,
    pub subresource_range: VkImageSubresourceRange,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union VkClearColorValue {
    pub float32: [f32; 4],
    pub int32: [i32; 4],
    pub uint32: [u32; 4],
}

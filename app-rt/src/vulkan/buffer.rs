use super::*;

pub(super) const GPU_BUFFER: u32 = 0x330;
pub(super) const GPU_MEMORY: u32 = 0x331;
const BUFFER_LIMIT: u64 = 16 * 1024 * 1024;
const TRANSFER_SRC: VkFlags = 1;
const TRANSFER_DST: VkFlags = 2;
const DEVICE_LOCAL: VkFlags = 1;

#[repr(C)]
pub struct VkBufferCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: VkFlags,
    pub size: VkDeviceSize,
    pub usage: VkFlags,
    pub sharing_mode: u32,
    pub queue_family_index_count: u32,
    pub queue_family_indices: *const u32,
}

#[repr(C)]
pub struct VkMemoryAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub allocation_size: VkDeviceSize,
    pub memory_type_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkMemoryRequirements {
    pub size: VkDeviceSize,
    pub alignment: VkDeviceSize,
    pub memory_type_bits: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkMemoryType {
    pub property_flags: VkFlags,
    pub heap_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkMemoryHeap {
    pub size: VkDeviceSize,
    pub flags: VkFlags,
}

#[repr(C)]
pub struct VkPhysicalDeviceMemoryProperties {
    pub memory_type_count: u32,
    pub memory_types: [VkMemoryType; 32],
    pub memory_heap_count: u32,
    pub memory_heaps: [VkMemoryHeap; 16],
}

#[repr(C)]
pub struct VkBufferMemoryBarrier {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub src_access_mask: VkFlags,
    pub dst_access_mask: VkFlags,
    pub src_queue_family_index: u32,
    pub dst_queue_family_index: u32,
    pub buffer: VkBuffer,
    pub offset: VkDeviceSize,
    pub size: VkDeviceSize,
}

#[repr(C)]
pub struct VkMemoryBarrier {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub src_access_mask: VkFlags,
    pub dst_access_mask: VkFlags,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkBufferCopy {
    pub src_offset: VkDeviceSize,
    pub dst_offset: VkDeviceSize,
    pub size: VkDeviceSize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkBufferImageCopy {
    pub buffer_offset: VkDeviceSize,
    pub buffer_row_length: u32,
    pub buffer_image_height: u32,
    pub image_subresource: VkImageSubresourceLayers,
    pub image_offset: VkOffset3D,
    pub image_extent: VkExtent3D,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VkImageSubresourceLayers {
    pub aspect_mask: VkFlags,
    pub mip_level: u32,
    pub base_array_layer: u32,
    pub layer_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct VkOffset3D {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

pub(super) fn buffer_id(handle: VkBuffer) -> bool {
    handle == u64::from(GPU_BUFFER)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceMemoryProperties(
    physical: VkPhysicalDevice,
    out: *mut VkPhysicalDeviceMemoryProperties,
) {
    if out.is_null() {
        return;
    }
    unsafe {
        out.write(VkPhysicalDeviceMemoryProperties {
            memory_type_count: 0,
            memory_types: [VkMemoryType::default(); 32],
            memory_heap_count: 0,
            memory_heaps: [VkMemoryHeap::default(); 16],
        })
    };
    access((), |s| {
        let physical_id = match s.physical_id(physical) {
            Ok(id) => id,
            Err(_) => return,
        };
        let Ok(reply) = s.call(wire::MEMORY_PROPERTIES, &[physical_id]) else {
            return;
        };
        let Ok(count) = reply.u32(12) else {
            return;
        };
        if reply.u64(4).ok() != Some(1)
            || count == 0
            || count > 32
            || reply.u64(16).ok() != Some(32)
        {
            return;
        }
        let mut properties = VkPhysicalDeviceMemoryProperties {
            memory_type_count: count,
            memory_types: [VkMemoryType::default(); 32],
            memory_heap_count: 1,
            memory_heaps: [VkMemoryHeap::default(); 16],
        };
        for i in 0..count as usize {
            let Ok(flags) = reply.u32(24 + i * 8) else {
                return;
            };
            let Ok(heap) = reply.u32(28 + i * 8) else {
                return;
            };
            properties.memory_types[i] = VkMemoryType {
                property_flags: flags,
                heap_index: heap,
            };
        }
        properties.memory_heaps[0].size = u64::from(s.gpu_memory_size.max(16 * 1024 * 1024));
        unsafe { out.write(properties) };
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateBuffer(
    device: VkDevice,
    info: *const VkBufferCreateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkBuffer,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && info.s_type == VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO
                && info.p_next.is_null()
                && info.flags == 0
                && (1..=BUFFER_LIMIT).contains(&info.size)
                && info.usage != 0
                && info.usage & !(TRANSFER_SRC | TRANSFER_DST) == 0
                && info.sharing_mode == VK_SHARING_MODE_EXCLUSIVE
                && info.queue_family_index_count == 0
                && info.queue_family_indices.is_null()
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if s.gpu_buffer {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        let size = u32::try_from(info.size).map_err(|_| VK_ERROR_FEATURE_NOT_PRESENT)?;
        s.call(wire::CREATE_BUFFER, &[DEVICE, GPU_BUFFER, size, info.usage])?
            .handle(GPU_BUFFER)?;
        s.gpu_buffer = true;
        s.gpu_buffer_size = info.size;
        s.gpu_buffer_usage = info.usage;
        unsafe { out.write(u64::from(GPU_BUFFER)) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroyBuffer(
    device: VkDevice,
    buffer: VkBuffer,
    alloc: *const VkAllocationCallbacks,
) {
    let _ = call(|s| {
        require(s.device_is(device) && buffer_id(buffer) && s.gpu_buffer && alloc.is_null())?;
        s.call(wire::DESTROY_BUFFER, &[DEVICE, GPU_BUFFER])?;
        s.gpu_buffer = false;
        s.gpu_buffer_size = 0;
        s.gpu_buffer_usage = 0;
        s.gpu_memory_bound = false;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetBufferMemoryRequirements(
    device: VkDevice,
    buffer: VkBuffer,
    out: *mut VkMemoryRequirements,
) {
    if out.is_null() {
        return;
    }
    unsafe { out.write(VkMemoryRequirements::default()) };
    access((), |s| {
        if !s.device_is(device) || !buffer_id(buffer) || !s.gpu_buffer {
            return;
        }
        let Ok(reply) = s.call(wire::BUFFER_REQUIREMENTS, &[DEVICE, GPU_BUFFER]) else {
            return;
        };
        let (Ok(size), Ok(alignment), Ok(bits)) = (reply.u64(12), reply.u64(20), reply.u32(28))
        else {
            return;
        };
        if size == 0 || alignment == 0 || bits == 0 {
            return;
        }
        unsafe {
            out.write(VkMemoryRequirements {
                size,
                alignment,
                memory_type_bits: bits,
            })
        };
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkAllocateMemory(
    device: VkDevice,
    info: *const VkMemoryAllocateInfo,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkDeviceMemory,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && info.s_type == VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO
                && info.p_next.is_null()
                && (1..=BUFFER_LIMIT).contains(&info.allocation_size)
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if s.gpu_memory {
            return Err(VK_ERROR_TOO_MANY_OBJECTS);
        }
        let properties = memory_properties(s)?;
        require(
            info.memory_type_index < properties.memory_type_count
                && properties.memory_types[info.memory_type_index as usize].property_flags
                    & DEVICE_LOCAL
                    != 0,
        )?;
        let size = u32::try_from(info.allocation_size).map_err(|_| VK_ERROR_FEATURE_NOT_PRESENT)?;
        s.call(
            wire::ALLOCATE_MEMORY,
            &[DEVICE, GPU_MEMORY, size, info.memory_type_index],
        )?
        .handle(GPU_MEMORY)?;
        s.gpu_memory = true;
        s.gpu_memory_size = info.allocation_size;
        s.gpu_memory_type = info.memory_type_index;
        unsafe { out.write(u64::from(GPU_MEMORY)) };
        Ok(())
    })
}

fn memory_properties(s: &mut State) -> Result<VkPhysicalDeviceMemoryProperties, VkResult> {
    let reply = s.call(wire::MEMORY_PROPERTIES, &[s.physical_for_device])?;
    let count = reply.u32(12)?;
    if reply.u64(4)? != 1 || count == 0 || count > 32 || reply.u64(16)? != 32 {
        return Err(VK_ERROR_DEVICE_LOST);
    }
    let mut result = VkPhysicalDeviceMemoryProperties {
        memory_type_count: count,
        memory_types: [VkMemoryType::default(); 32],
        memory_heap_count: 1,
        memory_heaps: [VkMemoryHeap::default(); 16],
    };
    for i in 0..count as usize {
        result.memory_types[i] = VkMemoryType {
            property_flags: reply.u32(24 + i * 8)?,
            heap_index: reply.u32(28 + i * 8)?,
        };
    }
    result.memory_heaps[0].size = u64::from(s.gpu_memory_size.max(16 * 1024 * 1024));
    Ok(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkFreeMemory(
    device: VkDevice,
    memory: VkDeviceMemory,
    alloc: *const VkAllocationCallbacks,
) {
    let _ = call(|s| {
        require(
            s.device_is(device)
                && memory == u64::from(GPU_MEMORY)
                && s.gpu_memory
                && alloc.is_null(),
        )?;
        require(!s.gpu_memory_bound)?;
        s.call(wire::FREE_MEMORY, &[DEVICE, GPU_MEMORY])?;
        s.gpu_memory = false;
        s.gpu_memory_size = 0;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkBindBufferMemory(
    device: VkDevice,
    buffer: VkBuffer,
    memory: VkDeviceMemory,
    offset: VkDeviceSize,
) -> VkResult {
    call(|s| {
        require(
            s.device_is(device)
                && buffer_id(buffer)
                && s.gpu_buffer
                && memory == u64::from(GPU_MEMORY)
                && s.gpu_memory
                && !s.gpu_memory_bound
                && offset == 0
                && s.gpu_memory_size >= s.gpu_buffer_size,
        )?;
        let requirements = s.call(wire::BUFFER_REQUIREMENTS, &[DEVICE, GPU_BUFFER])?;
        let bits = requirements.u32(28)?;
        require(s.gpu_memory_type < 32 && bits & (1 << s.gpu_memory_type) != 0)?;
        s.call(wire::BIND_BUFFER_MEMORY, &[DEVICE, GPU_BUFFER, GPU_MEMORY])?
            .success()?;
        s.gpu_memory_bound = true;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdFillBuffer(
    command: VkCommandBuffer,
    buffer: VkBuffer,
    offset: VkDeviceSize,
    size: VkDeviceSize,
    data: u32,
) {
    access((), |s| {
        if !s.buffer_is(command) || s.command != CommandState::Recording {
            return;
        }
        let result = (|| {
            require(
                buffer_id(buffer)
                    && s.gpu_buffer
                    && s.gpu_memory_bound
                    && s.gpu_buffer_usage & VK_BUFFER_USAGE_TRANSFER_DST_BIT != 0
                    && offset % 4 == 0
                    && size % 4 == 0
                    && size != 0
                    && offset
                        .checked_add(size)
                        .is_some_and(|end| end <= s.gpu_buffer_size),
            )?;
            s.call(
                wire::FILL_BUFFER,
                &[
                    COMMAND_BUFFER,
                    GPU_BUFFER,
                    offset as u32,
                    (offset >> 32) as u32,
                    size as u32,
                    (size >> 32) as u32,
                    data,
                ],
            )?;
            Ok::<(), VkResult>(())
        })();
        if result.is_err() {
            s.failed_recording = true;
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdCopyBuffer(
    command: VkCommandBuffer,
    src: VkBuffer,
    dst: VkBuffer,
    count: u32,
    regions: *const VkBufferCopy,
) {
    access((), |s| {
        if !s.buffer_is(command) || s.command != CommandState::Recording {
            return;
        }
        let result = (|| {
            require(
                count == 1
                    && !regions.is_null()
                    && buffer_id(src)
                    && buffer_id(dst)
                    && s.gpu_buffer
                    && s.gpu_memory_bound
                    && s.gpu_buffer_usage
                        & (VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT)
                        == (VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT),
            )?;
            let region = unsafe { regions.read() };
            require(
                region.size != 0
                    && region
                        .src_offset
                        .checked_add(region.size)
                        .is_some_and(|end| end <= s.gpu_buffer_size)
                    && region
                        .dst_offset
                        .checked_add(region.size)
                        .is_some_and(|end| end <= s.gpu_buffer_size),
            )?;
            s.call(
                wire::COPY_BUFFER,
                &[
                    COMMAND_BUFFER,
                    GPU_BUFFER,
                    GPU_BUFFER,
                    region.src_offset as u32,
                    (region.src_offset >> 32) as u32,
                    region.dst_offset as u32,
                    (region.dst_offset >> 32) as u32,
                    region.size as u32,
                    (region.size >> 32) as u32,
                ],
            )?;
            Ok::<(), VkResult>(())
        })();
        if result.is_err() {
            s.failed_recording = true;
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdCopyBufferToImage(
    command: VkCommandBuffer,
    src: VkBuffer,
    dst: VkImage,
    layout: u32,
    count: u32,
    regions: *const VkBufferImageCopy,
) {
    access((), |s| {
        if !s.buffer_is(command) || s.command != CommandState::Recording {
            return;
        }
        let result = (|| {
            require(
                buffer_id(src)
                    && s.gpu_buffer
                    && s.gpu_memory_bound
                    && s.gpu_buffer_usage & VK_BUFFER_USAGE_TRANSFER_SRC_BIT != 0
                    && layout == VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL
                    && count == 1
                    && !regions.is_null(),
            )?;
            let id = s.wsi.image(dst)?;
            let region = unsafe { regions.read() };
            let chain_extent = s.wsi.image_extent(dst)?;
            require(
                region.buffer_offset % 4 == 0
                    && region.buffer_row_length == 0
                    && region.buffer_image_height == 0
                    && region.image_subresource.aspect_mask == VK_IMAGE_ASPECT_COLOR_BIT
                    && region.image_subresource.mip_level == 0
                    && region.image_subresource.base_array_layer == 0
                    && region.image_subresource.layer_count == 1
                    && region.image_offset == VkOffset3D::default()
                    && region.image_extent
                        == VkExtent3D {
                            width: chain_extent.width,
                            height: chain_extent.height,
                            depth: 1,
                        },
            )?;
            let bytes = u64::from(chain_extent.width) * u64::from(chain_extent.height) * 4;
            require(
                region
                    .buffer_offset
                    .checked_add(bytes)
                    .is_some_and(|end| end <= s.gpu_buffer_size),
            )?;
            s.call(
                wire::COPY_BUFFER_TO_IMAGE,
                &[
                    COMMAND_BUFFER,
                    GPU_BUFFER,
                    id,
                    layout,
                    region.buffer_offset as u32,
                    (region.buffer_offset >> 32) as u32,
                    chain_extent.width,
                    chain_extent.height,
                ],
            )?;
            s.recorded_images |= s.wsi.image_bit(dst)?;
            Ok::<(), VkResult>(())
        })();
        if result.is_err() {
            s.failed_recording = true;
        }
    });
}

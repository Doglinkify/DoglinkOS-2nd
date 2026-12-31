use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateSwapchainKHR(
    device: VkDevice,
    info: *const VkSwapchainCreateInfoKHR,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkSwapchainKHR,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.device_is(device)
                && s.wsi.device_flags & SWAPCHAIN != 0
                && info.s_type == VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR
                && info.p_next.is_null()
                && info.flags == 0
                && alloc.is_null()
                && !out.is_null()
                && (MIN_IMAGES..=MAX_IMAGES as u32).contains(&info.min_image_count)
                && info.image_format == VK_FORMAT_B8G8R8A8_UNORM
                && info.image_color_space == VK_COLOR_SPACE_SRGB_NONLINEAR_KHR
                && info.image_array_layers == 1
                && info.image_usage == VK_IMAGE_USAGE_TRANSFER_DST_BIT
                && info.image_sharing_mode == VK_SHARING_MODE_EXCLUSIVE
                && info.pre_transform == VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR
                && info.composite_alpha == VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR
                && info.present_mode == VK_PRESENT_MODE_FIFO_KHR,
        )?;
        let surface = s.wsi.surface(info.surface)?;
        let old = if info.old_swapchain == 0 {
            None
        } else {
            Some(s.wsi.chain(info.old_swapchain)?)
        };
        if let Some(old) = old {
            let chain = s.wsi.chains[old].as_mut().unwrap();
            require(!chain.retired && chain.surface == info.surface)?;
            chain.retired = true;
        } else if s.wsi.chains.iter().flatten().any(|chain| !chain.retired) {
            return Err(VK_ERROR_NATIVE_WINDOW_IN_USE_KHR);
        }
        if info.image_extent != surface.extent || surface.extent != s.display_extent()? {
            return Err(VK_ERROR_OUT_OF_DATE_KHR);
        }
        let slot = s
            .wsi
            .chains
            .iter()
            .position(Option::is_none)
            .ok_or(VK_ERROR_TOO_MANY_OBJECTS)?;
        let len = info.min_image_count as usize;
        let created_staging = s.wsi.staging.is_none();
        if created_staging {
            s.wsi.staging = Some(backend::Staging::create(s, surface.extent)?);
        }
        let mut images = [0; MAX_IMAGES];
        for i in 0..len {
            if let Err(error) = backend::create_image(s, slot, i, surface.extent) {
                for j in 0..i {
                    backend::destroy_image(s, slot, j);
                }
                if created_staging {
                    s.wsi.staging.take().unwrap().destroy(s);
                }
                return Err(error);
            }
            images[i] = s.wsi.handle();
        }
        let handle = s.wsi.handle();
        s.wsi.chains[slot] = Some(Swapchain {
            handle,
            surface: surface.handle,
            extent: surface.extent,
            images,
            len,
            in_use: 0,
            ready: 0,
            last: len - 1,
            retired: false,
        });
        unsafe { out.write(handle) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroySwapchainKHR(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    alloc: *const VkAllocationCallbacks,
) {
    let _ = call(|s| {
        require(s.device_is(device) && alloc.is_null())?;
        if swapchain == 0 {
            return Ok(());
        }
        let slot = s.wsi.chain(swapchain)?;
        s.wait()?;
        let chain = s.wsi.chains[slot].take().unwrap();
        if s.recorded_images & (((1 << MAX_IMAGES) - 1) << (slot * MAX_IMAGES)) != 0 {
            match s.command {
                CommandState::Executable => s.command = CommandState::Spent,
                CommandState::Recording => s.failed_recording = true,
                _ => (),
            }
        }
        for i in 0..chain.len {
            backend::destroy_image(s, slot, i);
        }
        if s.wsi.chains.iter().all(Option::is_none)
            && let Some(staging) = s.wsi.staging.take()
        {
            staging.destroy(s);
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetSwapchainImagesKHR(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    count: *mut u32,
    out: *mut VkImage,
) -> VkResult {
    call(|s| {
        require(s.device_is(device))?;
        let slot = s.wsi.chain(swapchain)?;
        let chain = s.wsi.chains[slot].as_ref().unwrap();
        unsafe { list(count, out, &chain.images[..chain.len]) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkAcquireNextImageKHR(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    timeout: u64,
    semaphore: VkSemaphore,
    fence: VkFence,
    out: *mut u32,
) -> VkResult {
    call(|s| {
        require(s.device_is(device) && (semaphore != 0 || fence != 0) && !out.is_null())?;
        let slot = s.wsi.chain(swapchain)?;
        let chain = s.wsi.chains[slot].unwrap();
        if chain.retired {
            return Err(VK_ERROR_OUT_OF_DATE_KHR);
        }
        let mut signal = s.sync.unsignaled_fence(fence)?;
        if semaphore != 0 {
            signal |= unsafe { s.sync.semaphores(1, &semaphore, false) }?;
        }
        let Some(i) = (1..=chain.len)
            .map(|step| (chain.last + step) % chain.len)
            .find(|i| chain.in_use & (1 << i) == 0)
        else {
            if timeout == u64::MAX {
                return Err(VK_ERROR_FEATURE_NOT_PRESENT);
            }
            return Err(sync::finish_timeout(timeout));
        };
        let chain = s.wsi.chains[slot].as_mut().unwrap();
        chain.in_use |= 1 << i;
        chain.ready &= !(1 << i);
        chain.last = i;
        s.sync.set(signal, true);
        unsafe { out.write(i as u32) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkQueuePresentKHR(
    queue: VkQueue,
    info: *const VkPresentInfoKHR,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.queue_is(queue)
                && info.s_type == VK_STRUCTURE_TYPE_PRESENT_INFO_KHR
                && info.p_next.is_null()
                && info.swapchain_count == 1
                && !info.swapchains.is_null()
                && !info.image_indices.is_null(),
        )?;
        let result = (|| {
            s.wait()?;
            let slot = s.wsi.chain(unsafe { info.swapchains.read() })?;
            let index = unsafe { info.image_indices.read() } as usize;
            let chain = s.wsi.chains[slot].unwrap();
            require(index < chain.len && chain.in_use & chain.ready & (1 << index) != 0)?;
            let wait = unsafe {
                s.sync
                    .semaphores(info.wait_semaphore_count, info.wait_semaphores, true)
            }?;
            s.sync.set(wait, false);
            let result = backend::present(s, slot, index, chain.extent);
            if !s.host_pending {
                let chain = s.wsi.chains[slot].as_mut().unwrap();
                chain.in_use &= !(1 << index);
                chain.ready &= !(1 << index);
            }
            result
        })();
        if !info.results.is_null() {
            unsafe {
                info.results
                    .write(result.as_ref().map_or_else(|e| *e, |_| VK_SUCCESS))
            };
        }
        result
    })
}

fn host_layout(layout: u32) -> Option<u32> {
    match layout {
        VK_IMAGE_LAYOUT_PRESENT_SRC_KHR => Some(VK_IMAGE_LAYOUT_GENERAL),
        VK_IMAGE_LAYOUT_UNDEFINED
        | VK_IMAGE_LAYOUT_GENERAL
        | VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL => Some(layout),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdPipelineBarrier(
    buffer: VkCommandBuffer,
    src_stage: VkFlags,
    dst_stage: VkFlags,
    dependency: VkFlags,
    memory_count: u32,
    _memory_barriers: *const core::ffi::c_void,
    buffer_count: u32,
    _buffer_barriers: *const super::super::VkBufferMemoryBarrier,
    image_count: u32,
    image_barriers: *const VkImageMemoryBarrier,
) {
    access((), |s| {
        if !s.buffer_is(buffer) || s.command != CommandState::Recording {
            return;
        }
        let result = (|| {
            require(dependency == 0)?;
            if memory_count == 1
                && buffer_count == 0
                && image_count == 0
                && !_memory_barriers.is_null()
            {
                let barrier = unsafe { &*_memory_barriers.cast::<super::super::VkMemoryBarrier>() };
                require(
                    barrier.s_type == VK_STRUCTURE_TYPE_MEMORY_BARRIER && barrier.p_next.is_null(),
                )?;
                s.call(
                    wire::PIPELINE_BARRIER,
                    &[
                        COMMAND_BUFFER,
                        0,
                        src_stage,
                        dst_stage,
                        barrier.src_access_mask,
                        barrier.dst_access_mask,
                    ],
                )?;
                return Ok::<(), VkResult>(());
            }
            require(buffer_count == 0 && image_count == 1 && !image_barriers.is_null())?;
            require(buffer_count == 0 && image_count == 1 && !image_barriers.is_null())?;
            let barrier = unsafe { &*image_barriers };
            require(
                barrier.s_type == VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER
                    && barrier.p_next.is_null()
                    && barrier.src_queue_family_index == VK_QUEUE_FAMILY_IGNORED
                    && barrier.dst_queue_family_index == VK_QUEUE_FAMILY_IGNORED
                    && barrier.subresource_range.entire_color(),
            )?;
            let id = s.wsi.image(barrier.image)?;
            let old = host_layout(barrier.old_layout).ok_or(VK_ERROR_FEATURE_NOT_PRESENT)?;
            let new = host_layout(barrier.new_layout)
                .filter(|&x| x != VK_IMAGE_LAYOUT_UNDEFINED)
                .ok_or(VK_ERROR_FEATURE_NOT_PRESENT)?;
            s.call(
                wire::PIPELINE_BARRIER,
                &[
                    COMMAND_BUFFER,
                    id,
                    old,
                    new,
                    src_stage,
                    dst_stage,
                    barrier.src_access_mask,
                    barrier.dst_access_mask,
                ],
            )?;
            let bit = 1 << (id - backend::image_id(0, 0));
            s.recorded_images |= bit;
            if barrier.new_layout == VK_IMAGE_LAYOUT_PRESENT_SRC_KHR {
                s.recorded_present |= bit;
            } else {
                s.recorded_present &= !bit;
            }
            Ok::<(), VkResult>(())
        })();
        if result.is_err() {
            s.failed_recording = true;
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdClearColorImage(
    buffer: VkCommandBuffer,
    image: VkImage,
    layout: u32,
    color: *const VkClearColorValue,
    count: u32,
    ranges: *const VkImageSubresourceRange,
) {
    access((), |s| {
        if !s.buffer_is(buffer) || s.command != CommandState::Recording {
            return;
        }
        let result = (|| {
            require(
                !color.is_null()
                    && !ranges.is_null()
                    && count == 1
                    && matches!(
                        layout,
                        VK_IMAGE_LAYOUT_GENERAL | VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL
                    )
                    && unsafe { ranges.read().entire_color() },
            )?;
            let id = s.wsi.image(image)?;
            let [r, g, b, a] = unsafe { (*color).uint32 };
            s.call(
                wire::CLEAR_COLOR_IMAGE,
                &[COMMAND_BUFFER, id, layout, r, g, b, a],
            )?;
            let bit = 1 << (id - backend::image_id(0, 0));
            s.recorded_images |= bit;
            s.recorded_present &= !bit;
            Ok::<(), VkResult>(())
        })();
        if result.is_err() {
            s.failed_recording = true;
        }
    });
}

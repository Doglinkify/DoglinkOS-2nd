use super::*;

fn mode(extent: VkExtent2D) -> VkDisplayModeParametersKHR {
    VkDisplayModeParametersKHR {
        visible_region: extent,
        refresh_rate: 25_000,
    }
}

fn display_extent(s: &mut State, physical: VkPhysicalDevice) -> Result<VkExtent2D, VkResult> {
    require(s.wsi.instance_flags & DISPLAY != 0)?;
    s.physical_id(physical)?;
    s.display_extent()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceDisplayPropertiesKHR(
    physical: VkPhysicalDevice,
    count: *mut u32,
    out: *mut VkDisplayPropertiesKHR,
) -> VkResult {
    call(|s| {
        let extent = display_extent(s, physical)?;
        unsafe {
            list(
                count,
                out,
                &[VkDisplayPropertiesKHR {
                    display: DISPLAY_HANDLE,
                    display_name: c"DoglinkOS Virtual Scanout".as_ptr(),
                    physical_dimensions: VkExtent2D::default(),
                    physical_resolution: extent,
                    supported_transforms: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
                    plane_reorder_possible: 0,
                    persistent_content: 0,
                }],
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceDisplayPlanePropertiesKHR(
    physical: VkPhysicalDevice,
    count: *mut u32,
    out: *mut VkDisplayPlanePropertiesKHR,
) -> VkResult {
    call(|s| {
        display_extent(s, physical)?;
        unsafe {
            list(
                count,
                out,
                &[VkDisplayPlanePropertiesKHR {
                    current_display: DISPLAY_HANDLE,
                    current_stack_index: 0,
                }],
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDisplayPlaneSupportedDisplaysKHR(
    physical: VkPhysicalDevice,
    plane: u32,
    count: *mut u32,
    out: *mut VkDisplayKHR,
) -> VkResult {
    call(|s| {
        display_extent(s, physical)?;
        require(plane == 0)?;
        unsafe { list(count, out, &[DISPLAY_HANDLE]) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDisplayModePropertiesKHR(
    physical: VkPhysicalDevice,
    display: VkDisplayKHR,
    count: *mut u32,
    out: *mut VkDisplayModePropertiesKHR,
) -> VkResult {
    call(|s| {
        let extent = display_extent(s, physical)?;
        require(display == DISPLAY_HANDLE)?;
        unsafe {
            list(
                count,
                out,
                &[VkDisplayModePropertiesKHR {
                    display_mode: MODE_HANDLE,
                    parameters: mode(extent),
                }],
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateDisplayModeKHR(
    physical: VkPhysicalDevice,
    display: VkDisplayKHR,
    info: *const VkDisplayModeCreateInfoKHR,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkDisplayModeKHR,
) -> VkResult {
    call(|s| {
        let extent = display_extent(s, physical)?;
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        if display != DISPLAY_HANDLE
            || info.s_type != VK_STRUCTURE_TYPE_DISPLAY_MODE_CREATE_INFO_KHR
            || !info.p_next.is_null()
            || info.flags != 0
            || info.parameters != mode(extent)
            || !alloc.is_null()
            || out.is_null()
        {
            return Err(VK_ERROR_INITIALIZATION_FAILED);
        }
        unsafe { out.write(MODE_HANDLE) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDisplayPlaneCapabilitiesKHR(
    physical: VkPhysicalDevice,
    display_mode: VkDisplayModeKHR,
    plane: u32,
    out: *mut VkDisplayPlaneCapabilitiesKHR,
) -> VkResult {
    call(|s| {
        let extent = display_extent(s, physical)?;
        require(display_mode == MODE_HANDLE && plane == 0 && !out.is_null())?;
        let origin = VkOffset2D::default();
        unsafe {
            out.write(VkDisplayPlaneCapabilitiesKHR {
                supported_alpha: VK_DISPLAY_PLANE_ALPHA_OPAQUE_BIT_KHR,
                min_src_position: origin,
                max_src_position: origin,
                min_src_extent: extent,
                max_src_extent: extent,
                min_dst_position: origin,
                max_dst_position: origin,
                min_dst_extent: extent,
                max_dst_extent: extent,
            })
        };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateDisplayPlaneSurfaceKHR(
    instance: VkInstance,
    info: *const VkDisplaySurfaceCreateInfoKHR,
    alloc: *const VkAllocationCallbacks,
    out: *mut VkSurfaceKHR,
) -> VkResult {
    call(|s| {
        let info = unsafe { info.as_ref() }.ok_or(VK_ERROR_INITIALIZATION_FAILED)?;
        require(
            s.instance_is(instance)
                && s.wsi.instance_flags & (DISPLAY | SURFACE) == DISPLAY | SURFACE
                && info.s_type == VK_STRUCTURE_TYPE_DISPLAY_SURFACE_CREATE_INFO_KHR
                && info.p_next.is_null()
                && info.flags == 0
                && info.display_mode == MODE_HANDLE
                && info.plane_index == 0
                && info.plane_stack_index == 0
                && info.transform == VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR
                && info.alpha_mode == VK_DISPLAY_PLANE_ALPHA_OPAQUE_BIT_KHR
                && alloc.is_null()
                && !out.is_null(),
        )?;
        if s.wsi.surface.is_some() {
            return Err(VK_ERROR_NATIVE_WINDOW_IN_USE_KHR);
        }
        let extent = s.display_extent()?;
        if info.image_extent != extent {
            return Err(VK_ERROR_INITIALIZATION_FAILED);
        }
        let handle = s.wsi.handle();
        s.wsi.surface = Some(Surface { handle, extent });
        unsafe { out.write(handle) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroySurfaceKHR(
    instance: VkInstance,
    surface: VkSurfaceKHR,
    alloc: *const VkAllocationCallbacks,
) {
    let _ = call(|s| {
        require(s.instance_is(instance) && alloc.is_null())?;
        if surface != 0 {
            s.wsi.surface(surface)?;
            require(
                s.wsi
                    .chains
                    .iter()
                    .flatten()
                    .all(|chain| chain.surface != surface),
            )?;
            s.wsi.surface = None;
        }
        Ok(())
    });
}

fn physical_surface(
    s: &mut State,
    physical: VkPhysicalDevice,
    surface: VkSurfaceKHR,
) -> Result<(u32, Surface), VkResult> {
    require(s.wsi.instance_flags & SURFACE != 0)?;
    let physical = s.physical_id(physical)?;
    let surface = s.wsi.surface(surface)?;
    if surface.extent != s.display_extent()? {
        return Err(VK_ERROR_SURFACE_LOST_KHR);
    }
    Ok((physical, surface))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceSupportKHR(
    physical: VkPhysicalDevice,
    family: u32,
    surface: VkSurfaceKHR,
    out: *mut VkBool32,
) -> VkResult {
    call(|s| {
        let (physical, _) = physical_surface(s, physical, surface)?;
        require(!out.is_null())?;
        let mut props = [VkQueueFamilyProperties::default(); wire::MAX_FAMILIES];
        let n = s.families(physical, &mut props)?;
        require((family as usize) < n)?;
        let entry = props[family as usize];
        unsafe {
            out.write(u32::from(
                entry.queue_count != 0 && entry.queue_flags & 1 != 0,
            ))
        };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceCapabilitiesKHR(
    physical: VkPhysicalDevice,
    surface: VkSurfaceKHR,
    out: *mut VkSurfaceCapabilitiesKHR,
) -> VkResult {
    call(|s| {
        let (_, surface) = physical_surface(s, physical, surface)?;
        require(!out.is_null())?;
        unsafe {
            out.write(VkSurfaceCapabilitiesKHR {
                min_image_count: MIN_IMAGES,
                max_image_count: MAX_IMAGES as u32,
                current_extent: surface.extent,
                min_image_extent: surface.extent,
                max_image_extent: surface.extent,
                max_image_array_layers: 1,
                supported_transforms: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
                current_transform: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
                supported_composite_alpha: VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
                supported_usage_flags: VK_IMAGE_USAGE_TRANSFER_DST_BIT,
            })
        };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceFormatsKHR(
    physical: VkPhysicalDevice,
    surface: VkSurfaceKHR,
    count: *mut u32,
    out: *mut VkSurfaceFormatKHR,
) -> VkResult {
    call(|s| {
        physical_surface(s, physical, surface)?;
        unsafe {
            list(
                count,
                out,
                &[VkSurfaceFormatKHR {
                    format: VK_FORMAT_B8G8R8A8_UNORM,
                    color_space: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR,
                }],
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfacePresentModesKHR(
    physical: VkPhysicalDevice,
    surface: VkSurfaceKHR,
    count: *mut u32,
    out: *mut u32,
) -> VkResult {
    call(|s| {
        physical_surface(s, physical, surface)?;
        unsafe { list(count, out, &[VK_PRESENT_MODE_FIFO_KHR]) }
    })
}

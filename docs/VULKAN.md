# Native Venus Vulkan ICD (static, experimental)

DoglinkOS has a statically linked Vulkan C ABI in `dlos_app_rt::vulkan`. It executes this documented subset through `/dev/venus` and a real host Vulkan driver. The builder installs **`/bin/vulkan-probe` as a separate guest ELF**. It tests queue execution with timestamp queries, then creates a fullscreen display surface and swapchain. It acquires different images, submits real Vulkan color clears, and checks the Virtio-GPU framebuffer. A recreated swapchain's final frame is produced by filling a device-local Vulkan buffer, copying between buffer regions, and copying the result into a swapchain image before presentation; the QEMU test verifies these pixels in guest memory and, with `--check-sdl`, in the actual X11 window.

This is **not** a conformant Vulkan 1.0 implementation, a Mesa port, a Linux Vulkan ICD, or a dynamic Vulkan loader. It accepts Vulkan 1.0 application requests for the documented subset; the separate boot diagnostic prints the host API version. Native fullscreen presentation uses a subset of `VK_KHR_surface`, `VK_KHR_display`, and `VK_KHR_swapchain`. Arbitrary Vulkan binaries, graphics and compute pipelines, multiple application buffers or allocations, host-mapped application memory, general-purpose images, and windowed presentation are not supported. DoglinkOS has no `libvulkan.so` loading path for this driver.

## Build and run

Build with the existing `doglinkos-build` skill. Boot with `--virtio-gpu-venus` and the firmware/host settings documented in [VENUS.md](VENUS.md). Run `vulkan-probe` in the guest shell. The result should start with:

```text
vulkan-probe: GPU timestamp readback passed
vulkan-probe: swapchain presentation passed
```

The `gpu-venus` QEMU test runs the standalone application three times in addition to the boot probe, OpenGL and VirGL checks. It requires real timestamp replies, red/green/blue framebuffer pixels, swapchain recreation and cleanup of the Venus contexts and blobs. The `gpu` and `gpu-gl` tests verify that the same guest program reports `/dev/venus unavailable` without Venus.

To write another program, use [the standalone probe](../apps/vulkan-probe/src/main.rs) as the static-link example. Rust callers import `dlos_app_rt::vulkan`. The exported entry points are Vulkan C ABI symbols for static callers using their Vulkan headers; a C program must still be linked for DoglinkOS with a native entry point and the Rust runtime. `vkGetInstanceProcAddr` and `vkGetDeviceProcAddr` return null for unsupported functions. The driver also exports `vk_icdGetInstanceProcAddr`, `vk_icdGetPhysicalDeviceProcAddr` and `vk_icdNegotiateLoaderICDInterfaceVersion`; only the native static dispatch path is supported.

## Supported Vulkan calls

| Area | Entry points and bounds |
| --- | --- |
| Instance | `vkEnumerateInstanceVersion`, `vkEnumerateInstanceLayerProperties`, `vkEnumerateInstanceExtensionProperties`, `vkCreateInstance`, `vkDestroyInstance`. One live instance per process; no layers. Enable `VK_KHR_surface` and `VK_KHR_display` for fullscreen presentation. |
| Physical and logical devices | `vkEnumeratePhysicalDevices`, `vkGetPhysicalDeviceQueueFamilyProperties`, `vkEnumerateDeviceExtensionProperties`, `vkCreateDevice`, `vkDestroyDevice`, `vkGetDeviceQueue`. Up to eight physical devices and sixteen families; one logical device and one queue, no optional features. Enable `VK_KHR_swapchain` and choose a graphics queue for presentation. |
| Command buffers | `vkCreateCommandPool`, `vkDestroyCommandPool`, `vkAllocateCommandBuffers`, `vkFreeCommandBuffers`, `vkBeginCommandBuffer`, `vkEndCommandBuffer`, `vkResetCommandBuffer`. One application pool and one primary buffer, without inheritance. |
| Execution | `vkQueueSubmit`, `vkQueueWaitIdle`, `vkDeviceWaitIdle`. Up to one submit and one command buffer per call. The ICD checks completion by polling an internal host fence, not by issuing a blocking Vulkan wait to the renderer. |
| Synchronization | `vkCreateSemaphore`, `vkDestroySemaphore`, `vkCreateFence`, `vkDestroyFence`, `vkGetFenceStatus`, `vkResetFences`, `vkWaitForFences`. Up to sixteen live guest binary sync objects. Submit waits must already be signaled; a submit signaling guest objects completes on the host before publishing those signals. |
| Queries | `vkCreateQueryPool`, `vkDestroyQueryPool`, `vkCmdResetQueryPool`, `vkCmdWriteTimestamp`, `vkGetQueryPoolResults`. One timestamp pool with up to eight queries, top/bottom of pipe, tightly packed 64-bit results, no extra flags. |
| Display | `vkGetPhysicalDeviceDisplayPropertiesKHR`, `vkGetPhysicalDeviceDisplayPlanePropertiesKHR`, `vkGetDisplayPlaneSupportedDisplaysKHR`, `vkGetDisplayModePropertiesKHR`, `vkCreateDisplayModeKHR`, `vkGetDisplayPlaneCapabilitiesKHR`, `vkCreateDisplayPlaneSurfaceKHR`. One virtual display, one plane, and the native extent. |
| Surface | `vkDestroySurfaceKHR`, `vkGetPhysicalDeviceSurfaceSupportKHR`, `vkGetPhysicalDeviceSurfaceCapabilitiesKHR`, `vkGetPhysicalDeviceSurfaceFormatsKHR`, `vkGetPhysicalDeviceSurfacePresentModesKHR`. One fullscreen surface per instance. |
| Swapchain | `vkCreateSwapchainKHR`, `vkDestroySwapchainKHR`, `vkGetSwapchainImagesKHR`, `vkAcquireNextImageKHR`, `vkQueuePresentKHR`. Two or three images, one active chain plus one retired chain for recreation, one chain per present call. |
| Buffer transfers | `vkGetPhysicalDeviceMemoryProperties`, `vkCreateBuffer`, `vkDestroyBuffer`, `vkGetBufferMemoryRequirements`, `vkAllocateMemory`, `vkFreeMemory`, `vkBindBufferMemory`, `vkCmdFillBuffer`, `vkCmdCopyBuffer`, `vkCmdCopyBufferToImage`. One device-local buffer and one allocation per logical device, at most 16 MiB each; transfer-src/dst usage only. Host mapping is not exposed. |
| Swapchain image commands | `vkCmdPipelineBarrier` (one global memory barrier or one whole-image color barrier) and `vkCmdClearColorImage` (full image). `vkCmdCopyBufferToImage` accepts a tightly packed full image. Use `VK_IMAGE_LAYOUT_PRESENT_SRC_KHR` before presenting. |

The ICD targets single-threaded guest programs and does not support allocation callbacks or extension chains. Its fullscreen path accepts BGRA8 UNORM in the sRGB nonlinear color space, one layer, opaque alpha, identity transform, exclusive sharing, and `VK_IMAGE_USAGE_TRANSFER_DST_BIT`. The only present mode is synchronous FIFO: a single caller presents frames in order, and each call submits the scanout update before returning; the virtual output is not synchronized to a physical display's vblank. Unsupported extension names return `VK_ERROR_EXTENSION_NOT_PRESENT`. A normal 2D or VirGL-only boot returns `VK_ERROR_INCOMPATIBLE_DRIVER` from `vkCreateInstance`.

## `/dev/venus` ABI

The kernel enables the device after a successful boot-time Venus roundtrip and a sufficient host-visible aperture. It shares four mailbox slots with `/dev/virgl`. Each open has at most one Venus context and one kernel-mapped reply page. `close` of the last reference schedules host cleanup. The driver uses the existing write/read/close syscalls; the old VirGL format, syscall and framebuffer ABIs are unchanged.

The binary framing is the [VirGL 16-byte mailbox header](VIRGL.md#device-protocol-v1) with magic `VNV1`. `OPEN` (`1`) and `CLOSE` (`2`) have empty request/reply payloads. `CALL` (`3`) takes a little-endian `u32` command ID followed by the little-endian `u32` arguments below. A successful mailbox reply contains the corresponding bounded Venus wire response, including the command ID. For calls that return a `VkResult`, it is in the response, not the mailbox status.

| Command IDs | `CALL` arguments, in order |
| --- | --- |
| `137` enumerate instance version | None |
| `0` create instance; `1` destroy instance | Instance ID |
| `2` enumerate physical devices | Instance ID, capacity (0 for count only; up to 8; assigned IDs start at `0x10`) |
| `7` get queue families | Physical device ID, capacity (0 for count only; up to 16) |
| `11` create device | Physical device ID, new device ID, queue family, priority (`f32` bits) |
| `12` destroy device | Device ID |
| `155` get queue | Device ID, queue family, new queue ID |
| `85` create command pool | Device ID, new pool ID, queue family, flags |
| `88` allocate command buffer; `89` free command buffer | Device ID, command pool ID, buffer ID |
| `90` begin command buffer; `91` end command buffer | Buffer ID, then flags for `90` only |
| `47` create query pool | Device ID, new pool ID, count (up to 8) |
| `129` record query reset | Buffer ID, query pool ID, first query, count |
| `130` record timestamp | Buffer ID, query pool ID, query, stage |
| `49` get query results | Device ID, query pool ID, first query, count |
| `35` create fence; `38` get fence status; `36` destroy fence | Device ID, fence ID |
| `18` submit | Queue ID, command buffer ID, fence ID |
| `86` destroy command pool; `48` destroy query pool | Device ID, respective pool ID |
| `92` reset command buffer | Buffer ID, flags |
| `8` get memory properties | Physical device ID |
| `54` create image; `50` create buffer | Device ID, new object ID, width and height for an image or byte size and usage flags for a buffer |
| `31` image requirements; `30` buffer requirements | Device ID, respective object ID |
| `21` allocate memory; `22` free memory | Device ID, memory ID, then byte size and memory type for `21` only |
| `29` bind image memory; `28` bind buffer memory | Device ID, image or buffer ID, memory ID |
| `55` destroy image; `51` destroy buffer | Device ID, respective object ID |
| `119` record color clear | Command buffer ID, image ID, layout, four 32-bit color words |
| `118` record buffer fill | Command buffer ID, buffer ID, offset low/high, size low/high, fill word |
| `112` copy buffer | Command buffer ID, source and destination buffer IDs, then source, destination, and byte size as low/high words |
| `115` copy buffer to image | Command buffer ID, source buffer, image, layout, source offset low/high, width, height |
| `126` record barrier | Global memory: source/destination stage and access masks. Image: image ID, old and new layout, source/destination stage and access masks. |
| `116` record staging copy | Command buffer ID, image ID, staging buffer ID, width, height |
| `0xff000001` display info | None; reply appends width and height to the command ID |
| `0xff000002` map staging memory | Staging memory ID (`0x321`), page-rounded byte size |
| `0xff000003` unmap staging memory | None |
| `0xff000004` present | Native width and height |

The typed encoders in [`venus_user.rs`](../kernel/src/virtio_gpu/venus_user.rs) and [`venus_user/wsi.rs`](../kernel/src/virtio_gpu/venus_user/wsi.rs) check argument lengths and bounds. Application transfer memory is limited to one device-local buffer and one allocation per logical device; the dedicated presentation staging blob is a separate kernel-controlled allocation. The protocol does not pass raw user command streams, guest pointers, arbitrary blob IDs or MMIO offsets to the host. One CPU-ring fence orders each reply before the kernel reads it. The file protocol is intended for trusted guest clients; it is not a GPU sandbox.

Presentation copies the rendered Vulkan image into a host-coherent staging buffer and waits for its Vulkan fence. The kernel reads that allocation through a Virtio resource blob and updates the existing framebuffer and scanout, without changing the framebuffer ABI. Only one session owns the presentation mapping at a time. This path uses a copy rather than zero-copy display, leaves the kernel console and cursor intact, and does not provide a window compositor or physical vblank synchronization.

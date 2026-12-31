# Venus Vulkan transport

The guest performs a boot-time Vulkan smoke test through a real Venus context on QEMU's `virtio-gpu-gl-pci`. It uses a mappable host 3D blob for replies to `vkEnumerateInstanceVersion`, `vkCreateInstance`, `vkEnumeratePhysicalDevices`, and `vkDestroyInstance`. A successful test enables a separate `/dev/venus` interface for the [native static Vulkan ICD](VULKAN.md), subject to a sufficient host-visible aperture.

## Host requirements

- QEMU with `virtio-gpu-gl-pci`, `venus=on`, `blob=on`, `hostmem`, and the SDL/OpenGL display backend. The builder selects a 256 MiB PCI host-visible window and a separate shared memfd backend for guest RAM.
- A matching Venus-enabled virglrenderer **and its render server**. Debian provides `virgl_render_server` in `virgl-server` (normally `/usr/libexec/virgl_render_server`). `RENDER_SERVER_EXEC_PATH` can point to a matching executable outside its installed location.
- A Vulkan loader with a working host ICD. A software-only host can use Mesa Lavapipe (Debian package `mesa-vulkan-drivers`); `VK_DRIVER_FILES` can select its ICD manifest. `LIBGL_ALWAYS_SOFTWARE=1` selects software OpenGL for the separate VirGL renderer, not the Vulkan ICD. `vulkaninfo --summary` on the host should list a physical device before testing the guest.

## Run and verify

From the patched kernel checkout:

```sh
cargo +nightly-2026-07-23 run --locked -p builder -- --serial-console
LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a --server-args='-screen 0 1600x1000x24' \
  python3 -I scripts/validate-virtio-gpu.py --mode gpu-venus
```

For an interactive run, use `--virtio-gpu-venus` in place of `--virtio-gpu-gl` in the [builder boot command](VIRGL.md#run-it). Do not combine them or use `--headless` or `--vnc`; use Xvfb on hosts without a graphical session. In the guest shell, enter `vulkan-probe`. The QEMU test requires the startup diagnostic and three independent guest application launches. Each checks host Vulkan timestamps, presents red, green and blue through a recreated fullscreen swapchain, and checks scanout pixels. It also checks reply and staging blob cleanup, VirGL and OpenGL. A capset reported by the host or a QEMU device property alone does not pass. With X11, `xwd` and `xwininfo`, add `--check-sdl` to verify the final blue frame in the host window and save `vulkan-scanout.xwd`.

## Transport scope

The driver bounds-checks the 64-bit PCI host-visible shared memory capability and negotiates blob resources and context initialization. It checks capset 4 for Venus wire format 1 and shared reply blob support. The reply page is mapped into the kernel only; a CPU-ring fence orders each reply before the guest reads it. The kernel then destroys the Vulkan instance and Venus context and unmaps/releases the blob. Normal VirGL and framebuffer interfaces are unchanged. Explicit Vulkan/renderer errors in the smoke test are diagnostic; they do not disable the VirGL path if the Virtio transport remains usable.

The static ICD adds per-open reply blobs and a bounded Vulkan command and synchronization subset. The fullscreen swapchain path requires an exportable host-coherent staging allocation and a host-visible window of at least 32 MiB. It copies into the existing Virtio-GPU scanout rather than attaching a host image directly. Full Vulkan and windowed presentation still require general guest memory and object management, more Vulkan command coverage and a window-system integration. See the [Mesa Venus driver documentation](https://docs.mesa3d.org/drivers/venus.html) and [QEMU Virtio-GPU documentation](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html).

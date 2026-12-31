---
name: doglinkos-build
description: Build the DoglinkOS-2nd Virtio-GPU port and validate 2D, VirGL, the OpenGL subset, and the static Venus Vulkan ICD in QEMU.
---

Run from the patched DoglinkOS-2nd checkout root. Use `nightly-2026-07-23`, which is compatible with the pinned `x2apic` and `x86_64` dependencies. Do not change the default toolchain or `Cargo.lock` just to compile.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
rustup toolchain install --profile minimal nightly-2026-07-23 --target x86_64-unknown-none
cargo +nightly-2026-07-23 check --locked -p DoglinkOS-2nd --target x86_64-unknown-none
cargo +nightly-2026-07-23 run --locked -p builder -- --serial-console
```

The builder creates `DoglinkOS-2nd.img` and `initrd.img` in the checkout without launching QEMU. Use QEMU x86_64, Python 3 and matching OVMF CODE/VARS templates. On Debian the default paths are `/usr/share/OVMF/OVMF_CODE_4M.fd` and `/usr/share/OVMF/OVMF_VARS_4M.fd`. The test copies the VARS template and uses a snapshot of the guest disk. For other locations pass `--ovmf /path/to/CODE.fd --ovmf-vars /path/to/VARS.fd`.

```sh
for mode in gpu gpu-no-edid virtio-vga std no-display; do
  python3 -I scripts/validate-virtio-gpu.py --mode "$mode" || exit 1
done
```

Check the printed temporary directory for the serial log, Virtio trace and pixel screenshots. In the 2D display modes, the test enters the shell, verifies `sysinfo`, and compares the RGB pattern drawn by `fbtest` through the old framebuffer ABI against the QMP screenshot. For Virtio it also checks both cursor commands. `no-display` verifies the serial-only fallback. PCI enumeration alone is not sufficient to pass.

For VirGL, QEMU needs its SDL/OpenGL backend and virglrenderer. On a host without a display, use Xvfb (with `xauth`) and Mesa software OpenGL:

```sh
LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a --server-args='-screen 0 1600x1000x24' \
  python3 -I scripts/validate-virtio-gpu.py --mode gpu-gl
```

This runs `virgl-demo` five times and `opengl-demo` twice in the guest shell, compares GPU readback pixels and checks QEMU's submission, transfer, and cleanup traces. The GL mode does not use QMP screenshots. To test interactively, use `--virtio-gpu-gl` and enter the demo commands in the guest shell. See `docs/VIRGL.md` and `docs/OPENGL.md`.

For `--mode gpu-venus` (builder: `--virtio-gpu-venus`), also provide a matching `virgl_render_server` and a working host Vulkan ICD. If they are not installed at their standard locations, set `RENDER_SERVER_EXEC_PATH` to the render server and `VK_DRIVER_FILES` to the ICD JSON (for software testing, Lavapipe). Run the same Xvfb command with `--mode gpu-venus`. This verifies the kernel Venus startup marker, both graphics demos, and three runs of the standalone `vulkan-probe` ELF. Each run must report `GPU timestamp readback passed` and `swapchain presentation passed`; QEMU's trace must show Venus context, reply blob and presentation blob cleanup. Under X11, add `--check-sdl` with `xwininfo` and `xwd` installed to verify the last frame in the actual QEMU window. The `gpu` and `gpu-gl` modes check that the app reports `/dev/venus unavailable` without Venus. The shipped lockfile adds only the local `vulkan-probe` package; upstream dependency versions are unchanged. See `docs/VENUS.md` and `docs/VULKAN.md`. Neither graphical flag supports `--headless` or `--vnc`.

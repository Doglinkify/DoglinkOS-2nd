# VirGL 3D on DoglinkOS-2nd

This is a bounded native VirGL guest interface, not Linux DRM, a Mesa port, or a full implementation of every Virtio-GPU extension. A separate [OpenGL fixed-function subset](OPENGL.md) uses this device; see [VENUS.md](VENUS.md) for the independent experimental Vulkan path. VirGL targets QEMU `virtio-gpu-gl-pci` with SDL/OpenGL and virglrenderer. `sys_info(6–9)` and the syscall table are unchanged. Applications can present data read back from an off-screen texture by writing to the existing 2D framebuffer.

## Run it

From the patched DoglinkOS-2nd checkout, use `nightly-2026-07-23`. For a graphical session with local firmware:

```sh
cargo +nightly-2026-07-23 run --locked -p builder -- --boot --serial-console \
  --virtio-gpu-gl --serial stdio \
  --ovmf-code /usr/share/OVMF/OVMF_CODE_4M.fd \
  --ovmf-vars /usr/share/OVMF/OVMF_VARS_4M.fd
```

Run `virgl-demo` in the guest. It uses `/dev/virgl` from userspace to upload vertices, submit TGSI shaders and a draw call, read back a green triangle on a blue background, and draw the returned pixels through the existing framebuffer. The success line is `virgl-demo: triangle readback passed`. The earlier `virtio-gpu: VirGL render/readback passed` line is only the kernel startup self-test.

Automated validation with the Mesa software renderer:

```sh
cargo +nightly-2026-07-23 run --locked -p builder -- --serial-console
LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a --server-args='-screen 0 1600x1000x24' \
  python3 -I scripts/validate-virtio-gpu.py --mode gpu-gl
```

The test runs the userspace VirGL demo five times by default (`--virgl-runs N` overrides this). It checks the kernel self-test and the separate userspace render/readback, and checks QEMU's trace for command submission, readback and context destruction. The guest demo also checks malformed submissions, rejection of a resource owned by another open, partial texture upload/readback, and close-time cleanup. The same test runs `opengl-demo` twice. Pure 2D QEMU boot does not expose `/dev/virgl`.

## New public interfaces

- **Builder:** `--virtio-gpu-gl` selects `virtio-gpu-gl-pci` with SDL/OpenGL. It is mutually exclusive with `--virtio-gpu` and `--virtio-vga`, and cannot be used with `--headless` or `--vnc`. For an unattended GL run use Xvfb instead of `--headless`.
- **Guest device:** `/dev/virgl` appears when VirGL was negotiated and its startup self-test succeeded. There are four open slots, one context per open, and four resources per context. A descriptor inherited by `fork` shares the same session; open the device again for a separate session. Closing the last reference schedules cleanup in the idle worker.
- **Guest Rust client:** `dlos_app_rt::virgl::Device::open()` and `Device::request(op, body, result)` wrap the device protocol. `request` returns the response payload size, or a typed `virgl::Error`. Dropping the client closes it. `dlos_app_rt::virgl::abi` exports the wire constants and header encoder/decoder. It uses the existing file syscalls; no new syscall or libc dependency is required.
- **Guest shell:** `virgl-demo` exercises the interface and displays the verified triangle.
- **Host test script:** `--mode gpu-gl` and `--virgl-runs N` select VirGL testing and the number of repeated userspace runs (1–10).

### Device protocol v1

Use the existing file operations: open the device, write one complete binary request, and read its complete reply before writing another. The read operation is nonblocking; it returns 0 until a reply is ready. Use the counted read (`sys_read3`) and accumulate partial reads. `seek` is unsupported. A second write while a request or reply is outstanding is not accepted; the existing write syscall does not report a byte count. The Rust wrapper handles framing, waits with a guest-tick timeout, and marks the session unusable if it loses synchronization.

Requests and replies share a 16-byte little-endian header: bytes `0..4` are ASCII `VGL1`; offset 4 is the `u16` operation; offset 6 is the `u16` status (zero in requests); offset 8 is a `u32` request tag echoed by the reply; offset 12 is a `u32` payload length. At most 3072 payload bytes follow. Failure replies carry no payload. Requests with an unreadable header receive `INVALID` with zero operation/tag.

| Op | Request payload (all fields `u32` except indicated raw bytes) | Successful response |
| --- | --- | --- |
| `1 GET_CAPSET` | Empty. May be used before opening a context. | Capset ID and version, then raw host VirGL capset bytes. |
| `2 CREATE_CONTEXT` | Empty. Selects the host's default VirGL context type. | Empty. |
| `3 DESTROY_CONTEXT` | Empty. Also releases all resources still owned by the context. | Empty. |
| `4 CREATE_RESOURCE` | `kind, width, height`: kind 1 is a BGRA8 texture (1–256 texels per dimension); kind 2 is a vertex buffer (width 1–65536 bytes, height 1). | `resource_id`, usable in the returned open's VirGL command stream. |
| `5 DESTROY_RESOURCE` | `resource_id`. | Empty. |
| `6 UPLOAD` | `resource_id, x, y, width, height`, followed by tightly packed bytes. | Empty. |
| `7 SUBMIT` | A complete raw VirGL command stream, made up of 32-bit words. No additional wrapper or fence fields are required. | Empty; the reply follows Virtio fence completion. |
| `8 READBACK` | `resource_id, x, y, width, height`. | Tightly packed raw pixels or buffer bytes, after fence completion. |

Texture transfer coordinates are in texels, with BGRA byte order. Use `y=0, height=1` for buffers and specify `x`/`width` in bytes. Regions must be nonempty and in bounds. The payload cap permits at most 3052 upload data bytes or 3072 readback bytes per request, so large transfers must be split. The kernel owns and pins all DMA backing; applications do not supply DMA addresses or map Virtio queues. The driver checks ownership for typed resource operations and length framing for raw VirGL command streams. Host command validation is delegated to virglrenderer. This interface is intended for trusted guest clients; it is not a general GPU security sandbox.

Status codes: `0 OK`, `1 INVALID` (malformed or out-of-bounds data), `2 STATE` (wrong context state), `3 NO_SPACE` (quota/allocation), `4 HOST_REJECTED` (explicit host error response), `5 DEVICE_LOST` (queue or device failure), `6 NOT_FOUND` (unknown resource in this session). Fenced commands execute from the idle worker rather than holding a syscall or timer interrupt open.

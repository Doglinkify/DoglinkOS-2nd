# OpenGL fixed-function subset

DoglinkOS provides a small off-screen OpenGL API backed by the existing `/dev/virgl` channel. This is not a conformant OpenGL version, a Mesa port, `libGL.so`, EGL or GLX. It does not accept GLSL and does not manage windows, depth/stencil buffers, textures, or the rest of the OpenGL API. Applications outside this subset need a separate port.

## Public interfaces

A DoglinkOS Rust binary can import `dlos_app_rt::opengl`. Its exported C ABI entry points are declared in [`dlos_gl.h`](../app-rt/include/dlos_gl.h) for statically linked callers. The header does not include or require host OpenGL headers. No new syscall, dynamic loader, libc dependency or change to the framebuffer ABI is involved.

| Entry point | Supported behavior |
| --- | --- |
| `dlos_gl_create_context(width, height)` | Creates the process's current off-screen context, at 1–256 pixels per axis. Returns `0`, `-1` if `/dev/virgl` cannot be opened, `-2` for invalid dimensions, `-3` if already current or busy, or `-4` on setup error. |
| `dlos_gl_destroy_context()` | Releases context and GPU objects; close before `fork` or before creating a replacement. |
| `glClearColor`, `glClear` | Set the clear value and clear the color buffer. Clear is independent of the viewport. Depth/stencil bits have no effect. |
| `glViewport` | Set the viewport; extents are limited to 256 pixels. Coordinates use the lower-left origin. |
| `glBegin`, `glColor3f`, `glColor4f`, `glVertex2f`, `glVertex3f`, `glEnd` | Immediate-mode `GL_TRIANGLES`, at most 90 vertices per batch, identity transforms, interpolated RGBA colors, no depth test or blending. An incomplete trailing primitive is ignored. |
| `glReadPixels` | In-bounds `GL_RGBA` / `GL_UNSIGNED_BYTE` only, tightly packed four bytes per pixel, starting at the lower-left. Supply a buffer of at least `width * height * 4` bytes. Large reads are split across device messages. |
| `glGetError` | Returns and clears the oldest pending error in the single error slot. |

The implementation targets single-threaded, trusted guest programs. Calls submit VirGL work and wait for its fence; the underlying device worker still runs outside syscalls. Display the off-screen result by reading pixels and writing to the existing 2D framebuffer.

## Verify in QEMU

Start the patched kernel using the builder's `--virtio-gpu-gl` and enter `opengl-demo` in the guest shell. The demo calls the API above to clear and draw an interpolated triangle, reads the GPU pixels, checks color order, viewport origin, partial readback, and errors, and displays the result through the old framebuffer. The marker is `opengl-demo: fixed-function GPU readback passed`.

The automated `--mode gpu-gl` test runs the OpenGL demo twice and checks its specific VirGL submissions, transfers and context cleanup. Pure 2D mode verifies that the same demo reports `/dev/virgl unavailable`. See [VIRGL.md](VIRGL.md) for the QEMU build and launch commands.

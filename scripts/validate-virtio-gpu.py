#!/usr/bin/env python3
"""Drive a built DoglinkOS image through QMP and check guest framebuffer pixels."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import socket
import struct
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
PROMPT = b"[User@DoglinkOS-2nd /]$ "


def wait_for(check, process, label):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline and process.poll() is None:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {label}")


class Qmp:
    def __init__(self, sock):
        self.stream = sock.makefile("rwb", buffering=0)
        if "QMP" not in json.loads(self.stream.readline()):
            raise RuntimeError("Missing QMP greeting")
        self.command("qmp_capabilities")

    def command(self, name, **kwargs):
        request = json.dumps({"execute": name, "arguments": kwargs})
        self.stream.write(request.encode() + b"\n")
        while line := self.stream.readline():
            response = json.loads(line)
            if "return" in response:
                return response["return"]
            if "error" in response:
                raise RuntimeError(f"QMP {name}: {response['error']}")
        raise RuntimeError("Lost QMP connection")


def ppm(path):
    data = path.read_bytes()
    header = re.match(rb"P6\s+(?:#[^\n]*\n)*([0-9]+)\s+([0-9]+)\s+255[\r\n ]", data)
    if not header:
        raise RuntimeError(f"Unexpected PPM header: {path}")
    width, height = map(int, header.groups())
    pixels = data[header.end():]
    if len(pixels) != width * height * 3:
        raise RuntimeError(f"Incomplete PPM: {path}")
    return width, height, pixels


def sdl_blue_frame(work, name):
    windows = subprocess.check_output(["xwininfo", "-root", "-tree"], timeout=5)
    visible_scanout = re.escape(name.encode()) + rb'(?:-0)?\)'
    window = re.search(rb'^\s+(0x[0-9a-f]+) "[^"\n]*' + visible_scanout, windows, re.M)
    if not window:
        return False
    result = subprocess.run(["xwd", "-silent", "-screen", "-id", window[1].decode()],
                            capture_output=True, timeout=5)
    if result.returncode != 0:
        return False
    capture = result.stdout
    header = struct.unpack_from(">25I", capture)
    start, version, layout, _, width, height, xoffset, byte_order = header[:8]
    bpp, stride, _, red, green, blue = header[11:17]
    start += 12 * header[19]
    if version != 7 or layout != 2 or bpp != 32 or xoffset != 0 or byte_order not in (0, 1):
        raise RuntimeError("Unexpected XWD layout for the SDL scanout")
    if width < 320 or height < 240:
        return False
    order = "little" if byte_order == 0 else "big"
    # The shell can repaint its prompt over the left side after the probe exits.
    for x, y in ((width // 2, height // 4), (width * 3 // 4, height // 2), (width * 7 // 8, height * 3 // 4)):
        offset = start + y * stride + x * 4
        pixel = int.from_bytes(capture[offset:offset + 4], order)
        if pixel & (red | green | blue) != blue:
            return False
    (work / "vulkan-scanout.xwd").write_bytes(capture)
    return True


def run(args, work):
    serial = work / "serial.log"
    trace = work / "virtio.log"
    qmp_path = work / "qmp.sock"
    vars_image = work / "OVMF_VARS.fd"
    shutil.copyfile(args.ovmf_vars, vars_image)
    gl = args.mode in ("gpu-gl", "gpu-venus")
    native = gl or args.mode in ("gpu", "gpu-no-edid")
    display = "sdl,gl=on" if gl else "none"
    video = {
        "gpu-venus": ["-vga", "none", "-device", "virtio-gpu-gl-pci,hostmem=256M,blob=on,venus=on"],
        "gpu-gl": ["-vga", "none", "-device", "virtio-gpu-gl-pci"],
        "gpu": ["-vga", "none", "-device", "virtio-gpu-pci"],
        "gpu-no-edid": ["-vga", "none", "-device", "virtio-gpu-pci,edid=off"],
        "virtio-vga": ["-vga", "virtio"],
        "std": ["-vga", "std"],
        "no-display": ["-vga", "none"],
    }[args.mode]
    machine = ["-machine", "q35"]
    if args.mode == "gpu-venus":
        machine = ["-object", "memory-backend-memfd,id=guestmem,size=256M,share=on",
                   "-machine", "q35,memory-backend=guestmem"]
    window_name = work.name
    env = os.environ.copy()
    if args.check_sdl:
        env["SDL_VIDEODRIVER"] = "x11"
    with serial.open("wb") as log:
        command = [
            args.qemu, "-name", window_name, *machine, "-m", "256M", "-cpu", "qemu64,+x2apic",
            "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={args.ovmf}",
            "-drive", f"if=pflash,unit=1,format=raw,file={vars_image}",
            "-device", "ahci,id=dlos",
            "-drive", f"if=none,format=raw,id=boot,file={args.image}",
            "-device", "ide-hd,drive=boot,bus=dlos.0", "-snapshot", "-nic", "none",
            *video, "-display", display, "-monitor", "none", "-serial", "stdio", "-no-reboot",
            "-qmp", f"unix:{qmp_path},server=on,wait=off",
            "-trace", f"enable=virtio_gpu_*,file={trace}",
        ]
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=log, stderr=log, env=env) as proc:
            try:
                def serial_has(message):
                    data = serial.read_bytes()
                    if any(marker in data for marker in (
                        b"panic:", b"general protection fault, caused by instruction",
                        b"virtio-gpu: scanout stopped",
                    )):
                        time.sleep(0.5)
                        raise RuntimeError(serial.read_bytes()[-4096:].decode(errors="replace"))
                    return message in data

                def send(data):
                    proc.stdin.write(data)
                    proc.stdin.flush()

                def shell_command(name, expected, also=()):
                    before = serial.stat().st_size
                    send(name + b"\n")

                    def done():
                        serial_has(PROMPT)
                        new = serial.read_bytes()[before:]
                        if name + b": FAILED" in new or (
                            any(gate in new for gate in (b"/dev/virgl unavailable", b"/dev/venus unavailable"))
                            and b"unavailable" not in expected
                        ):
                            raise RuntimeError(new.decode(errors="replace"))
                        return (PROMPT in new.partition(expected)[2]
                                and all(marker in new for marker in also))

                    wait_for(done, proc, name.decode())

                wait_for(lambda: serial_has(PROMPT), proc, "DoglinkOS shell")
                send(b"sysinfo\n")
                wait_for(lambda: serial_has(b"Current kernel ticks:"), proc, "sysinfo")
                data = serial.read_bytes()
                matches = re.search(rb"Framebuffer: (\d+) x (\d+), pitch (\d+)", data)
                width, height, pitch = map(int, matches.groups())
                if args.mode == "no-display":
                    assert (width, height, pitch) == (0, 0, 0)
                    return

                virtio = native or args.mode == "virtio-vga"
                if virtio:
                    if (width, height, pitch) != (1280, 800, 5120):
                        raise RuntimeError(f"Unexpected framebuffer {(width, height, pitch)}:\n" +
                                           data[-4096:].decode(errors="replace"))
                    edid = b"0 EDID" if args.mode == "gpu-no-edid" else b"1 EDID"
                    assert b"virtio-gpu: 2D scanout initialized" in data and edid in data
                    if gl:
                        assert b"VirGL render/readback passed" in data
                    if args.mode == "gpu-venus" and b"Venus Vulkan instance/enumeration passed" not in data:
                        raise RuntimeError(data[-4096:].decode(errors="replace"))
                else:
                    assert width and height and b"virtio-gpu:" not in data

                with socket.socket(socket.AF_UNIX) as sock:
                    sock.settimeout(5)
                    sock.connect(str(qmp_path))
                    qmp = Qmp(sock)
                    if gl:
                        for _ in range(args.virgl_runs):
                            shell_command(b"virgl-demo", b"virgl-demo: triangle readback passed")
                        before = trace.stat().st_size
                        for _ in range(2):
                            shell_command(b"opengl-demo", b"opengl-demo: fixed-function GPU readback passed")
                        trace_data = trace.read_bytes()
                        gl_trace = trace_data[before:]
                        assert gl_trace.count(b"virtio_gpu_cmd_ctx_submit ctx 0x100") >= 6
                        assert gl_trace.count(b"virtio_gpu_cmd_res_xfer_fromh_3d res 0x100") >= 6
                        assert gl_trace.count(b"virtio_gpu_cmd_ctx_destroy ctx 0x100") >= 2
                        assert b"virtio_gpu_cmd_res_xfer_fromh_3d res 0x3" in trace_data
                        assert b"virtio_gpu_cmd_ctx_submit ctx 0x100" in trace_data
                        assert b"virtio_gpu_cmd_res_xfer_fromh_3d res 0x100" in trace_data
                        assert b"virtio_gpu_cmd_ctx_destroy ctx 0x100" in trace_data
                        assert b"virtio_gpu_cmd_ctx_destroy ctx 0x101" in trace_data
                        if args.mode == "gpu-venus":
                            assert b"virtio_gpu_cmd_res_create_blob res 0x4" in trace_data
                            assert trace_data.count(b"virtio_gpu_cmd_ctx_submit ctx 0x2,") >= 4
                            assert b"virtio_gpu_cmd_ctx_destroy ctx 0x2\n" in trace_data
                            assert b"virtio_gpu_cmd_res_unref res 0x4\n" in trace_data
                            before = len(trace_data)
                            for _ in range(3):
                                shell_command(b"vulkan-probe",
                                              b"vulkan-probe: GPU timestamp readback passed",
                                              also=(b"vulkan-probe: swapchain presentation passed",))
                            venus_trace = trace.read_bytes()[before:]
                            # The timestamp and WSI tests each open and close a Venus context.
                            assert venus_trace.count(b"virtio_gpu_cmd_ctx_create ctx 0x200,") == 6
                            assert venus_trace.count(b"virtio_gpu_cmd_ctx_submit ctx 0x200,") >= 60
                            assert venus_trace.count(b"virtio_gpu_cmd_ctx_destroy ctx 0x200\n") == 6
                            assert venus_trace.count(b"virtio_gpu_cmd_res_unref res 0x800\n") == 6
                            assert venus_trace.count(b"virtio_gpu_cmd_res_create_blob res 0x810,") == 3
                            assert venus_trace.count(b"virtio_gpu_cmd_res_unref res 0x810\n") == 3
                            if args.check_sdl:
                                wait_for(lambda: sdl_blue_frame(work, window_name), proc,
                                         "blue Vulkan frame in the QEMU SDL window")
                        else:
                            shell_command(b"vulkan-probe", b"vulkan-probe: /dev/venus unavailable")
                        qmp.command("quit")
                        proc.wait(timeout=5)
                        return

                    if args.mode == "gpu":
                        for demo in (b"virgl-demo", b"opengl-demo"):
                            shell_command(demo, demo + b": /dev/virgl unavailable")
                        shell_command(b"vulkan-probe", b"vulkan-probe: /dev/venus unavailable")

                    shell = work / "shell.ppm"
                    def visible_shell():
                        qmp.command("screendump", filename=str(shell))
                        _, _, pixels = ppm(shell)
                        return min(pixels) != max(pixels)

                    wait_for(visible_shell, proc, "non-blank shell scanout")

                    send(b"fbtest\n")
                    wait_for(lambda: serial_has(b"fbtest: press Enter"), proc, "framebuffer test command")
                    path = work / "fbtest.ppm"
                    expected = b"\xff\0\0" * 32 + b"\0\xff\0" * 32 + b"\0\0\xff" * 32

                    def check_image():
                        serial_has(PROMPT)
                        qmp.command("screendump", filename=str(path))
                        w, h, pixels = ppm(path)
                        return w == width and h == height and all(
                            pixels[y * w * 3:y * w * 3 + len(expected)] == expected
                            for y in (0, 8, 31)
                        )

                    wait_for(check_image, proc, "exact test pattern in GPU scanout")
                    if virtio:
                        def mouse_move(delta):
                            qmp.command("input-send-event", events=[
                                {"type": "rel", "data": {"axis": "x", "value": delta}},
                                {"type": "rel", "data": {"axis": "y", "value": delta}},
                            ])

                        def cursor_command(kind):
                            serial_has(PROMPT)
                            return any(
                                b"virtio_gpu_update_cursor" in line and kind in line
                                for line in trace.read_bytes().splitlines()
                            )

                        mouse_move(15)
                        wait_for(lambda: cursor_command(b", update, res 0x2"), proc, "cursor image update")
                        mouse_move(12)
                        wait_for(lambda: cursor_command(b", move, res 0x2"), proc, "cursor move")
                    prompts = serial.read_bytes().count(PROMPT)
                    send(b"\n")
                    wait_for(lambda: serial_has(PROMPT) and serial.read_bytes().count(PROMPT) > prompts,
                             proc, "return to shell from fbtest")
                    qmp.command("quit")
                    proc.wait(timeout=5)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qemu", default=os.environ.get("QEMU", "qemu-system-x86_64"))
    parser.add_argument("--image", type=Path, default=ROOT / "DoglinkOS-2nd.img")
    parser.add_argument("--ovmf", type=Path, default=Path("/usr/share/OVMF/OVMF_CODE_4M.fd"))
    parser.add_argument("--ovmf-vars", type=Path, default=Path("/usr/share/OVMF/OVMF_VARS_4M.fd"),
                        help="matching OVMF VARS template (copied for each run)")
    parser.add_argument("--mode", choices=("gpu", "gpu-no-edid", "gpu-gl", "gpu-venus", "virtio-vga", "std", "no-display"), default="gpu")
    parser.add_argument("--virgl-runs", type=int, default=5, choices=range(1, 11),
                        help="repeat the userspace demo to check resource reuse")
    parser.add_argument("--check-sdl", action="store_true",
                        help="verify the final Vulkan frame in the X11 SDL window (requires xwininfo and xwd)")
    args = parser.parse_args()
    if args.check_sdl and (args.mode != "gpu-venus" or not os.environ.get("DISPLAY")
                           or not all(shutil.which(tool) for tool in ("xwininfo", "xwd"))):
        parser.error("--check-sdl requires --mode gpu-venus, X11, xwininfo and xwd")
    work = Path(tempfile.mkdtemp(prefix="dlos-gpu-"))
    print(f"{args.mode}: logs and screenshots: {work}", flush=True)
    run(args, work)
    print(f"{args.mode}: PASS")


if __name__ == "__main__":
    main()

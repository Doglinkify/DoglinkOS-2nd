# Virtio-GPU：2D 显示、VirGL 与 Venus Vulkan

驱动支持 x86_64 的现代 Virtio PCI GPU (`1af4:1050`)，可以直接接管 `virtio-gpu-pci`，不要求固件提供线性 framebuffer。原生模式下，应用和终端写入同一块内核管理的 DMA framebuffer；空闲循环每四个调度 tick 最多提交一次 transfer/flush，不在 syscall 或定时器中复制整屏、获取 GPU 锁或等待设备。应用直接写入的像素在下次刷新时可见，不保证无撕裂。

控制队列和 cursor 队列使用不同的 split vring。控制命令逐条校验用过的描述符与响应 fence；收到显示变更事件时，驱动重新查询输出和可选 EDID，将固定大小的 framebuffer 镜像到启用的 scanout，不移动已经交给应用的地址。PS/2 与 USB HID 相对移动可更新硬件光标。如果没有 Virtio GPU，则沿用 Limine framebuffer；没有可用的 framebuffer 时，可用串口控制台，`sys_info(6–9)` 返回 0。设备复位后的初始化失败不能保证恢复该设备的固件画面。

## 已新增的接口

| 层级 | 新增接口 | 说明 |
| --- | --- | --- |
| builder | `--virtio-gpu` | 使用 `-vga none -device virtio-gpu-pci`。 |
| builder | `--virtio-gpu-gl` | 使用 `virtio-gpu-gl-pci` 与 SDL/OpenGL；与 `--headless`、`--vnc` 不兼容。 |
| builder | `--virtio-gpu-venus` | 使用 `virtio-gpu-gl-pci,hostmem=256M,blob=on,venus=on` 和共享 memfd 客户机内存。通过 [Venus 启动自测](VENUS.md)后可运行静态 Vulkan 客户机程序。与 `--headless`、`--vnc` 不兼容。 |
| builder | `--virtio-vga` | 使用支持固件 VGA 的 Virtio GPU。四个设备选项互斥。 |
| builder | `--ovmf-code PATH` | 使用指定的只读本地 OVMF CODE 镜像，无需联网下载。 |
| builder | `--ovmf-vars PATH` | 每次启动复制一份匹配的 OVMF VARS 模板，不修改模板。 |
| DoglinkOS Shell | `fbtest` | 用旧的 `sys_info(6–9)` 直接绘制红绿蓝测试条；按 Enter 返回。 |
| Guest 设备与 Rust 客户端 | `/dev/virgl`、`dlos_app_rt::virgl::{Device, abi}` | 使用现有文件 syscall 向 VirGL 提交、上传和回读；完整协议见 [VIRGL.md](VIRGL.md)。 |
| DoglinkOS Shell | `virgl-demo`、`opengl-demo` | 分别验证原始 VirGL 命令流，以及通过 `gl*` 接口绘制和回读的三角形。 |
| 用户态图形 API | `dlos_app_rt::opengl`、`dlos_gl.h` | [OpenGL 固定管线子集](OPENGL.md)，包括建/销毁离屏上下文、清屏、视口、立即模式三角形和 RGBA 回读。 |
| Guest 设备与用户态 API | `/dev/venus`、`dlos_app_rt::vulkan`、`vk*`、`vk_icd*` | [静态 Vulkan ICD 子集](VULKAN.md)：设备、队列、时间戳、`VK_KHR_display` 全屏 surface、`VK_KHR_swapchain` 获取/呈现/重建。`VNV1` 文件协议复用现有 syscall。 |
| 独立 Guest ELF | `/bin/vulkan-probe` | 在 Shell 运行 `vulkan-probe`，验证宿主 Vulkan 时间戳及通过交换链呈现的像素。 |
| 开发工具 | `python3 -I scripts/validate-virtio-gpu.py --mode MODE` | 支持 `gpu`、`gpu-no-edid`、`gpu-gl`、`gpu-venus`、`virtio-vga`、`std`、`no-display`；`--virgl-runs N` 指定原始 VirGL 演示的次数（1–10，默认 5）；可用 `--image`、`--ovmf`、`--ovmf-vars`、`--qemu` 指定环境。 |
| 项目 skill | `doglinkos-build` | 固定已验证的 Rust nightly，记录镜像构建与 QEMU 使用方式。 |

**未新增或更改 syscall 和 libc API。** 应用级 3D 通过 `/dev/virgl` 和 `/dev/venus` 的文件协议，不改变旧 framebuffer ABI。`sys_info(6/7/8/9)` 仍返回宽度、高度、可写地址和每行字节数，像素值仍为 `0x00RRGGBB`。有 GPU 时，返回的是该次启动选中的后备内存与模式，不保证与此前固件提供的地址或分辨率相同。为保证独立程序能反复启动，`kernel/src/task/process.rs` 在建立写时复制映射后刷新父进程的 TLB；`kernel/src/task/syscall.rs` 不变。

内部 Rust 接口见 `kernel/src/virtio_gpu.rs`：`init()` 枚举并初始化设备，返回显示尺寸、输出数、有效 EDID 数和可选 VirGL、Venus 自测结果；`poll()` 处理刷新；`framebuffer()` 提供固定的 CPU 绘制面；`pointer_motion(x, y)` 收集有符号相对移动。`FrameBuffer` 从 `console` 暴露给驱动使用。它们都不是用户 ABI。

### Guest → Virtio GPU 协议

- 基础 2D：`GET_DISPLAY_INFO` (`0x0100`)、`RESOURCE_CREATE_2D` (`0x0101`)、`SET_SCANOUT` (`0x0103`)、`RESOURCE_FLUSH` (`0x0104`)、`TRANSFER_TO_HOST_2D` (`0x0105`)、`RESOURCE_ATTACH_BACKING` (`0x0106`)。
- 显示与光标：可选 `GET_EDID` (`0x010a`)，以及 `UPDATE_CURSOR` (`0x0300`) 和 `MOVE_CURSOR` (`0x0301`)；设备配置中的 `EVENT_DISPLAY` 触发输出重绑。
- VirGL 内核自测与用户态命令：`GET_CAPSET_INFO` (`0x0108`)、`GET_CAPSET` (`0x0109`)、`CTX_CREATE/DESTROY/ATTACH_RESOURCE/DETACH_RESOURCE` (`0x0200`–`0x0203`)、`RESOURCE_CREATE_3D` (`0x0204`)、`TRANSFER_TO_HOST_3D` (`0x0205`)、`TRANSFER_FROM_HOST_3D` (`0x0206`)、`SUBMIT_3D` (`0x0207`)，以及清理用的 `RESOURCE_DETACH_BACKING` (`0x0107`) 和 `RESOURCE_UNREF` (`0x0102`)。
- Venus 启动自测与用户态 ICD：在 Capset `4` 的上下文中使用 `RESOURCE_CREATE_BLOB` (`0x010c`)、`RESOURCE_MAP_BLOB` (`0x0208`) 和 `RESOURCE_UNMAP_BLOB` (`0x0209`) 管理每个会话的宿主共享响应页，再以 `SUBMIT_3D` 执行 Vulkan 调用。内核自测验证实例和设备枚举；用户态 ICD 追加设备、队列、命令缓冲、同步和时间戳查询等操作。

VirGL 自测回读通过后才开放 `/dev/virgl`。`virgl-demo` 直接提交 VirGL 命令，`opengl-demo` 使用新增的 `gl*` 接口；两者均在客机用户态绘制并校验 GPU 回读。`/dev/venus` 仅在启动自测通过且宿主共享窗口足够大时开放。静态 Vulkan ICD 支持仅用于传输操作的全屏交换链；尚不支持着色器管线、窗口 surface 或通用 blob 管理。独立多屏、运行时改变 framebuffer 尺寸、gfxstream、UUID、PCI 热插拔、IOMMU 和 GPU 中断仍未实现。

## 构建和 QEMU 验证

在内核仓库根目录执行：

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo +nightly-2026-07-23 run --locked -p builder -- --serial-console
python3 -I scripts/validate-virtio-gpu.py --mode gpu
xvfb-run -a --server-args='-screen 0 1600x1000x24' \
  python3 -I scripts/validate-virtio-gpu.py --mode gpu-gl
```

测试脚本使用可丢弃的 OVMF VARS 副本和磁盘快照，避免一个设备拓扑的 UEFI 启动项污染另一个。它启动实际内核，等待 Shell，执行 `sysinfo`，并在 2D 模式执行 `fbtest`，用 QMP 截取画面和逐字节检查颜色；Virtio 模式另外检查光标 update/move 轨迹。GL 模式核对内核自测和用户态三角形的 fenced 回读及清理轨迹（SDL 的 GL scanout 不提供 QMP 截图所需的 CPU surface）。每次运行会打印串口、QEMU 轨迹和截图的临时目录。Xvfb 可用于无显示器的 GL 测试，但仍需要 QEMU 的 SDL/OpenGL 模块和 virglrenderer；软件渲染通过不代表硬件加速性能已验证。

手动使用本地固件启动：

```sh
cargo +nightly-2026-07-23 run --locked -p builder -- --boot --serial-console \
  --ovmf-code /usr/share/OVMF/OVMF_CODE_4M.fd \
  --ovmf-vars /usr/share/OVMF/OVMF_VARS_4M.fd --virtio-gpu --serial stdio
```

可把 `--virtio-gpu` 换成 `--virtio-gpu-gl`、`--virtio-gpu-venus` 或 `--virtio-vga`。省略设备选项时保留 QEMU 默认显示设备。Venus 专用的宿主依赖和 `gpu-venus` 测试见 [VENUS.md](VENUS.md)。

参考：[OASIS Virtio 规范](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)、[QEMU Virtio-GPU](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html)。

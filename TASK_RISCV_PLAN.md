# Task 子系统 RISC-V 支持计划（最小改动）

## 1. 目标

在不改变现有 x86_64 用户态 syscall ABI、任务模型和调度策略的前提下，让 `kernel/src/task` 能在 `riscv64` 构建并运行用户进程。目标是复用既有 `fork`、`exec`、`exit`、`waitpid`、文件系统和 IPC 的业务实现；每个架构仅实现其寄存器帧、页表、FPU、trap/syscall 入口和上下文切换胶水。

本计划的架构选择是：**静态分发统一收敛在 `kernel/src/arch/mod.rs` 的模块 re-export**。`arch/mod.rs` 保持现有风格，只 re-export 架构模块；`task` 通过这些模块提供的同名类型别名和自由函数调用架构胶水。不引入 trait object、运行时架构判断或通用寄存器帧。

## 2. 明确不做的事情

以下均不是本轮的重构目标，除非为 RISC-V 编译或正确性所必需：

- 保持 **`Process == Task`**：一个 `Process` 仍是一个可调度实体，不拆 `Process`/`Task`，不增加内核线程模型。
- 保持 **PID 等于 `TASKS: Vec<Option<Process>>` 的下标**；`CURRENT_TASK_ID`、PID 0 idle task 和已有表布局继续使用。
- 保持现有简单 scheduler：扫描 `TASKS`、比较 `tm`、重置时间片、idle fallback 的策略及大体控制流不变；不改 run queue、wait queue、SMP/per-CPU 或 scheduler trait。
- 保持现有 syscall 编号、参数含义、返回寄存器和用户程序可见结果不变；不设计 POSIX/Linux ABI，也不切换到标准 x86_64 `syscall` 指令。
- 保持“用户指针默认可信”的现状；本轮不引入 `UserPtr`、`copy_from_user`、fault recovery 或 `EFAULT`。
- 不顺带重写 IPC、FD 表、procfs、VFS、CoW 策略、ELF 装载语义或权限模型。
- 不在本轮实现多 hart/SMP；RISC-V 首期按 BSP 单 hart 运行。

## 3. 最小公共边界

### 3.1 `arch/mod.rs` 是唯一的静态选择点

`arch/mod.rs` **保持现有风格，只 re-export 架构模块**；不从该文件 re-export `ProcessContext`、页表类型或具体函数。为 task 添加一个由目标架构实现的同名模块，例如：

```rust
// kernel/src/arch/mod.rs
#[cfg(target_arch = "riscv64")]
pub use riscv64::{cpu, fpu, halt, inputdev, interrupt, memory, pci, platform_interrupts, task, uart};

#[cfg(target_arch = "x86_64")]
pub use x86_64::{cpu, fpu, halt, inputdev, interrupt, memory, pci, platform_interrupts, task, uart};
```

每个 `arch/{x86_64,riscv64}/task.rs` 都以相同名称导出最小胶水面：`ProcessContext`、`ArchPageTable`、`ORIGINAL_KERNEL_ADDRESS_SPACE`、`activate_address_space`、`switch_context` 等。若架构需要在中断入口安装前配置特权级切换 CPU 状态，还导出 `init_privilege_transition_cpu`；该函数由架构中断初始化路径调用，而非由 process/task 创建调用。`task` 统一经由 `crate::arch::task::...` 使用这些胶水。

这只是静态 `cfg` 的模块 re-export：

- `task/process.rs` 继续持有 `page_table` 和 `context`，但字段类型从 x86 crate 类型改为 `crate::arch::task::{ArchPageTable, ProcessContext}`。
- `task/sched.rs` 继续决定下一个 PID，但将 CR3/SATP 激活、寄存器/TLS/FPU 保存恢复委派给 `crate::arch::task::switch_context(...)`。
- `task/mod.rs` 保留 task 初始化语义，但调用 `crate::arch::task::activate_address_space(...)`；特权级切换 CPU 状态（x86 的 GDT/TSS，以及 RISC-V 未来所需的 trap/内核栈准备）由各自架构的中断初始化路径在入口安装前完成，并留在 `arch/*`。
- 通用层不得匹配 x86 的 `Cr3`、`FsBase`、`SegmentSelector`、`OffsetPageTable` 或 RISC-V 的 `satp`、CSR、`sstatus`。

这里**不**定义“所有架构寄存器的统一结构”。`ProcessContext` 是静态选择出的架构 TrapFrame 类型：x86_64 为当前的保存布局，RISC-V 为与 trap 汇编严格匹配的布局。

### 3.2 syscall 业务和入口分层，但 ABI 不变

保留 `task/syscall.rs` 中 syscall 编号、表项顺序、每个 syscall 的逻辑参数和逻辑返回槽位。例如：

| syscall | 既有逻辑输入/输出约定，必须保持 |
| --- | --- |
| `write` | `fd=rdi`、`ptr=rsi`、`size=rcx` |
| `exec` | `path=rdi`、`len=rcx` |
| `brk` | 输入 `rdi`，返回/旧值 `rsi` |
| `getpid` / `getticks` | 返回 `rcx` |
| `open` | `path=rdi`、`len=rcx`、create=`r10`，返回 `rsi` |
| 文件读/seek/mount/IPC | 保持当前 `ProcessContext` 字段使用与返回字段 |

x86_64 保持 `int 0x80` 和当前 `ProcessContext` 栈布局不变。新增 RISC-V trap glue：从 RISC-V syscall ABI（`a7` 为编号，`a0..a5` 为传参载体）读写寄存器，并映射到上述**逻辑** `ProcessContext` 槽位后调用共同 dispatcher。dispatcher 返回后把所有可能承载返回值的逻辑槽位写回 RISC-V frame。这样用户态 RISC-V runtime 可以通过架构包装维持与现有 API 相同的 syscall 编号、函数签名、参数和结果，而不迫使 syscall 业务层变为 RISC-V 特化。

### 3.3 最小 RISC-V 上下文与地址空间能力

RISC-V 首期实现必须提供：

1. `#[repr(C)] ProcessContext`，字段偏移与 `riscv64_trap_entry` 保存区域一一对应，含通用寄存器、返回 PC（`sepc`）和返回状态（`sstatus`）所需值。
2. 可由 trap handler 修改的 frame 指针；调度后 trap return 必须从新进程的 frame 恢复并 `sret`。
3. `ArchPageTable`：能创建 task 0 地址空间、克隆用户映射供 fork/CoW 使用、清理用户映射供 exec/exit 使用，并能激活（写 `satp` + `sfence.vma`）。
4. RISC-V FPU 状态保存恢复，或在首期明确禁止用户 FPU 且保证内核不错误保存/恢复；不能让不同进程静默共享浮点寄存器。
5. 用户/内核 trap 栈切换。当前 RISC-V trap 使用 Limine 建立的内核栈，不能直接用于多进程；首期必须为进程提供足够的内核 trap 栈，并通过 `sscratch`（或等价且经验证的方案）在 U→S trap 时切换。

## 4. 原子提交计划

### 1. `docs: add minimal RISC-V task port plan`

提交本文档，冻结“最小通用化”边界：`Process == Task`、PID 即 Vec 下标、scheduler 基本不动、用户指针可信、syscall ABI 不变，以及 `arch/mod.rs` 静态分发决策。

**验收：** 文档评审；无代码行为改动。

### 2. `arch: expose static task glue from arch module`

在 `arch/x86_64/` 新建或整理 `task.rs`，将 x86 专属 task 操作从 `task` 内部迁出：CR3 激活、FS base、FXSAVE/FXRSTOR、特权级切换 CPU 初始化（GDT/TSS）和必要的上下文操作。GDT/TSS 初始化命名为 `init_privilege_transition_cpu`，由 x86 中断初始化路径在 IDT 安装前调用一次，而非由 task 初始化重复调用。`arch/x86_64/mod.rs` 导出该模块，`arch/mod.rs` 按既有风格用 `cfg` re-export `task` 模块；x86 后端先实现全部同名胶水符号。

`task/process.rs` 改为从 `crate::arch::task` 引入 `ProcessContext`、`ArchPageTable` 和原始内核地址空间标识；`task/sched.rs` 改为调用 `arch::task::switch_context`。除依赖归属外不得改变 `TASKS`、PID、状态机和选任务算法。

**验收：**

- x86_64 `cargo check`、`cargo fmt --all -- --check`；
- x86 QEMU 启动，现有 `fork -> exec`、timer 抢占、idle fallback 均可运行；
- syscall 编号、x86 `int 0x80` 汇编及现有用户程序无需改动。

### 3. `task: separate architecture syscall entry from common dispatcher`

将当前 x86 `syscall_handler`/裸汇编入口移到 `arch/x86_64/syscall.rs`，但保持其汇编、保存顺序和 `int 0x80` IDT 注册行为不变。`task/syscall.rs` 保留 syscall table 和业务实现，增加一个由 arch glue 调用的公共 dispatch 函数。

此提交只抽入口，不能修改 syscall 编号、逻辑寄存器字段约定、用户态 wrapper、VFS/IPC 行为或可信用户指针假设。

**验收：**

- x86_64 check；
- x86 上覆盖 write、fork、exec、exit/waitpid、open/read/close、IPC 基础路径；
- 对比重构前后应用 runtime 的 syscall wrapper，无签名或调用约定变化。

### 4. `arch: define RISC-V trap frame and syscall register glue`

将 RISC-V `riscv64_trap_entry` 的 256-byte 保存区正式建模为 `#[repr(C)] ProcessContext`，为每个汇编保存槽建立常量偏移断言或编译期/测试期布局检查。trap handler 改为接收 `&mut ProcessContext`，并读取、写回 `sepc`/`sstatus`。

新增 `arch/riscv64/syscall.rs`：识别 U-mode `ecall`，推进 `sepc` 越过 `ecall`，将 `a7/a0..a5` 映射到通用 syscall dispatcher 使用的逻辑槽位，随后把 dispatcher 改动后的返回槽位写回约定的 RISC-V 返回寄存器。S-mode 异常、未知 exception 和非 syscall trap 继续沿用明确的报错/停机路径。

**验收：**

- `riscv64gc-unknown-none-elf`（或项目实际 target）下 kernel check；
- QEMU RISC-V 中执行仅返回常量的测试 syscall，验证 `sepc` 前进一次、无无限 trap，返回值正确；
- x86 syscall 回归不变。

### 5. `arch: add RISC-V task address spaces and context activation`

实现 RISC-V `ArchPageTable` 与 `activate_address_space`，以当前内核 `satp` 为模板创建 task 0 的独立页表；实现 x86 现有 `r_copy`/`r_free` 所需的最小等价能力：复制内核映射、映射用户 ELF 页、fork 时共享用户物理页并清除写位用于 CoW、释放用户及完整地址空间。

实现 `ORIGINAL_KERNEL_ADDRESS_SPACE` 的 RISC-V 对应物，确保 process exit 释放自身页表前先切至原内核页表，随后 scheduler 激活下一个 task 的 `satp`。所有 `satp` 修改后执行正确范围的 `sfence.vma`。

**验收：**

- RISC-V check；
- QEMU RISC-V：task 0 初始化、独立 `satp` 激活、用户 ELF 最少可执行到 syscall；
- fork 后父子地址空间根不同、只读共享页引用计数正确；退出后页表和用户页不泄漏；
- x86 CoW/page-fault 回归。

### 6. `arch: switch RISC-V tasks from timer and syscall paths`

实现 `arch/riscv64/task.rs` 的 `switch_context`：保存当前 trap frame、激活 next 的地址空间、恢复 next frame，并处理 RISC-V TLS/FPU 状态。`task/sched.rs` 不改选择策略，只通过 `arch::switch_context` 完成实际切换。

将 RISC-V `platform_interrupts::handle_timer_interrupt` 改为接收并转交当前 trap frame 给现有 `task::sched::timer` 等价入口；保留 timer rearm。删除当前每 tick 打印 `.` 的临时调试输出，避免调度后日志淹没控制台。

**验收：**

- RISC-V QEMU：两个可运行 process 在 timer 中断后交替获得 CPU；
- 无 runnable 普通进程时稳定回到 PID 0；
- `waitpid` 仍按既有“目标 PID 消失时唤醒”语义工作；
- x86 scheduler 行为、`tm` 重置和 idle fallback 无变化。

### 7. `arch: add RISC-V user trap stack and return path`

补齐 U-mode 到 S-mode 的可靠内核栈切换：每个现有 `Process` 增加最小必要的 RISC-V 专属栈/上下文字段，或由其 `ProcessContext`/arch sidecar 管理；进入 trap 时交换 `sp` 与 `sscratch`，返回用户态前恢复。不得把用户栈作为内核 trap 保存区，也不得继续所有 process 共用 Limine 初始内核栈。

同时完成首次从 kernel 进入 task 0 用户态的 RISC-V 返回帧构造（用户 `sepc`、用户 `sp`、`sstatus.SPP/SPIE`、用户页表已激活）。保持 x86 `iretq` 初始化路径原样。

**验收：**

- RISC-V QEMU：用户态连续 syscall、timer 打断和 syscall 返回后栈值稳定；
- 两个进程的 trap stack 地址不同；
- 在用户任务运行时触发 timer 不破坏内核或用户寄存器；
- x86 启动路径无代码行为变化。

### 8. `task: enable shared process implementation on RISC-V`

解除 `lib.rs` 中 `task`、`vfs` 及 task 所需依赖的 x86-only 编译门槛；将确实属于 x86 的实现留在 `arch/x86_64`，而不是给通用 task 增加伪 `cfg`。如果 ELF 解析仍使用 `goblin`，将其依赖调整为两架构均可用的依赖范围；不改变 ELF 装载规则。

处理因跨架构编译暴露出的最小类型差异，例如 `usize/u64` 转换、架构页表类型、仅 x86 的 segment selector 分支。`sys_info` 中“PID 0 返回 Ring0”的 x86 行为必须显式隔离在 x86 glue；RISC-V 不能伪造 x86 selector，但其他 info 编号和结果保持可用。

**验收：**

- x86_64 与 RISC-V target 都能 `cargo check`；
- RISC-V QEMU 可从 task 0 fork、child exec 用户 ELF、child exit、parent waitpid；
- 文件 syscall 和 IPC syscall 在 RISC-V 用户程序上完成基本冒烟测试；
- x86 全部既有启动及应用回归通过。

### 9. `builder: add RISC-V task syscall smoke tests`

在 `builder-riscv` 或现有测试入口添加可重复执行的 RISC-V QEMU 冒烟镜像/脚本。用户测试程序只使用既有 runtime 暴露的 syscall API，验证 ABI 未被改变，而不是通过内核内部函数绕过 syscall 入口。

建议测试序列：`getpid/getticks`、stdout write、fork 返回值分叉、child exec、parent waitpid、open/read/close、IPC create/send/recv、重复 timer 抢占。日志使用稳定标记，以脚本可断言的方式报告通过或失败。

**验收：** 单命令可运行 RISC-V QEMU 并在超时前得到所有通过标记；同类 x86 smoke test（如已有）持续通过。

### 10. `docs: document RISC-V user task support and limits`

更新 README/架构文档，记录已支持的 RISC-V task/syscall 路径、已验证 QEMU 配置、用户 ABI 与 x86 的语义兼容说明，以及首期限制：单 hart、可信用户指针、无内核线程、PID/任务表模型未改变。

**验收：** 文档中的构建和运行命令在干净环境可复现；限制与代码实际行为一致。

## 5. 合并门槛和风险点

每个代码提交至少执行：

```sh
cargo fmt --all -- --check
cargo check -p DoglinkOS-2nd --target <对应目标>
```

涉及启动、trap 或切换的提交必须额外跑对应 QEMU。最终必须同时通过 x86_64 与 RISC-V 的 syscall smoke test。

下列问题阻断合并：

- 修改现有 syscall 编号、参数/返回语义，或让 x86 用户程序 ABI 改变；
- RISC-V `ecall` 不前进 `sepc` 导致无限 trap；
- 在错误页表仍激活时释放当前 process 页表；
- U-mode trap 使用用户栈或所有任务共享一个不安全的内核保存栈；
- RISC-V 上不同 process 共享未保存的 FPU/TLS 状态；
- 为迁移而改写 PID/`TASKS`/scheduler 选择策略，或借机引入未验证的大规模 task 重构；
- x86 `fork/exec/waitpid`、CoW、timer 调度或 IPC 出现回归。

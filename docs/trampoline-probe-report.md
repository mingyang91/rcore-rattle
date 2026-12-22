# 跳板探针回报：`__restore` 的指令表、模型与生成的汇编

日期 2026-12-22，分支 `mingyang91/trampoline-probe`，起点 `3036bd1`。

## 结论

能证。Rattle 在 CPU 模型上证明了真实的 40 条指令表：从 `trap_return` 跳入时的状态出发，全程没有异常；结束时 x1 到 x31 和 sepc 来自 TrapContext 页（sepc 的最低位按硬件规则清零），satp 是目标任务的，特权级是用户态。定理是 `restore()` 的合约，没有用公理，也没有跳过检查；现有合约给不出的事实写成了定理的前提。

部署用的汇编由同一张表在 rt2rs 之后生成，内核用它在本机 QEMU 上启动通过，40 条机器码与表逐条一致。

四个改表的反例都在预期的目标上失败，但都停在形状检查上，没有直接检验 CPU 模型。参考检查器 ch2b、ch3b、ch4b、ch4 在探针里没有运行，改由正式 PR 的 CI 运行。

主人已决定跳板汇编全做，走正式 PR 和 GitHub CI，探针到此结束。

| 项 | 状态 | 说明 |
| --- | --- | --- |
| 1 指令表 | 做到 | `kernel/src/trampoline.rt`，枚举加 `[Instr; 40]` |
| 2 CPU 模型 | 做到 | `kernel/specs/Cpu.antt`，写成后第一次检查就通过 |
| 3 证明 | 做到 | `kernel/specs/Trampoline.antt` 与 `kernel/proofs/Lib.antt` 的最后一条；`bazel build //kernel` 通过 |
| 4 生成汇编 | 部分做到 | 生成、替换、启动、机器码核对都做了；参考检查器没有运行，改由正式 PR 的 CI 运行 |
| 5 反例 | 部分做到 | `mutants/trampoline.tsv` 的四个改表的反例都在预期的目标上失败；SPP 为 1 的反例没有重跑，见“反例”一节 |

## 没有完成的原因

参考检查器没有运行，是因为执行环境的权限检查。主人允许在共用 Linux 主机上新建目录并运行检查器，但向那里写入代码和参考仓库的命令仍被拦下，没有执行，也没有换别的办法执行。那台主机上已有 QEMU、`nightly-2024-05-02` 和编译内核用的 Rust 1.100.0。

## 主人的问题：汇编走 DSL 模型，再走真汇编

汇编在 rt2rs 之后生成。`tools/trampoline-asm/main.rs` 以 `#[path]` 引入 `target/gen/kernel/trampoline.rs`，与编进内核的是同一份文件，读取 `restore()` 的返回值并打印汇编。rt2rs 和往返检查都没有改动。

验证时走模型、部署时走真汇编，在这个结构里不需要条件编译：合约针对这张表，汇编由这张表打印，两半都已走通。

### `cfg`

Rattle 的 `.rt` 文件只接受 `cfg(test)`。上游 `tests/errors/tests/conditions.rt` 和 `conditions.stderr` 记录了编译器对 `#[cfg(not(test))]` 和 `#[cfg_attr(test, total)]` 的报错：“outside a `.rs` file, the only condition is `cfg(test)`”。`crate_features` 只作用于 crate 里的 `.rs` 文件（`docs/REFERENCE.md`）。上游的威胁模型还说明，条件为假的代码既不检查也不证明（`docs/THREAT_MODEL_DETAILS.md`）。所以 `cfg` 无法用来切换模型与真汇编。

### HAL 的两个实现

据推断可行，没有做试验。内核已经对 `Hal` 泛型，平台实现在 `os/src/platform.rs`，不经过 Rattle；另写一个在 `.rt` 里证明满足合约的模型实现，不需要改内核。它能说明合约可以被满足。“真汇编的行为与模型一致”仍由审阅保证（TRUST.md T4、A4），因为 Rattle 看不到平台实现。Rattle 不支持 `asm!` 和 `core::arch`（`docs/REFERENCE.md`）。它的 `asm fn` 会证明机器码，但文档只描述 x86-64，而且只能对参数做计算，不涉及 CSR 和页表。

指令表的做法把需要审阅的部分缩小为 CPU 模型、生成器和汇编器。

## 模型

状态包括通用寄存器、pc、satp、`old`、stvec、sscratch、sepc、sstatus 和是否在用户态。每步取指和读内存都经 `specs.paging.translate` 查页表并检查权限。

**写 satp 之后的 `sfence.vma`。** 写 satp 时，旧值记入 `old`。`old` 有值时，取指要求新旧两个地址空间都把 pc 翻译到同一物理地址，并且都允许执行；读内存和再次写 satp 都不通过。`sfence.vma` 清除 `old`。依据是特权规范对 SFENCE.VMA 的说明：实现可以使用自上一次相关 SFENCE.VMA 以来任何时刻有效过的翻译。条文已核对（riscv-isa-manual 主分支的 `src/priv/supervisor.adoc`，2026-12-22 读取）：“An implicit read of the memory-management data structures may return any translation for an address that was valid at any time since the most recent SFENCE.VMA that subsumes that address.” 同一文件还写明，写 satp 本身不使任何地址翻译缓存失效。`KernelMap` 和 `Home` 的最后一项给出两个空间都把跳板页映射到 `strampoline / 4096`，权限为 5（R、X），预计足以满足这个要求。

**相对规范的简化：**

- 只有 S 态；用户态、异常处理和中断处理都表示为“不通过”。
- sstatus 的 SIE 为 1 时，任何一步都不通过，因为这时可能先发生中断。
- 带 U 位的页一律拒绝，MXR 按 0 处理。
- satp 只接受模式 8，ASID 不建模。
- CSR 按写入值保存，只有 sepc 的最低位清零，其他 WARL 字段不建模。
- PMP、调试触发器、大小端和 `menvcfg` 不建模，见 A1 和 A10。
- 每条指令四字节，生成器用 `.option norvc` 保证。
- 大页视为无翻译，与 `translate` 相同。

## 证明

定理是 `specs.trampoline.Restores`。证明分四段，不会一次展开 40 步：

1. **前 8 条（`prologue`）：** 逐条推。第一条在内核地址空间取指；第二条 `sfence.vma` 取指时，新旧两个地址空间都要通向同一处，用 `KernelMap` 和 `Home` 的跳板映射得出；其余在任务的地址空间。
2. **30 条 `ld`（`load_next`、`finish`）：** 对剩余条数归纳。不变式 `Mid` 说：CSR 已恢复，x2 仍指向 TrapContext 页，已经执行过的每条 `ld` 的目标寄存器等于页里的值。
3. **最后两条（`finish` 的基础情形）：** 恢复 x2，再 `sret`。
4. **用到真实的表（`restores_by`）：** 表的形状由计算核对：开头 8 条和最后 2 条逐条相等，中间 30 条都从自己的槽加载，而且 x1、x3 到 x31 都被覆盖。

`restores_by` 对任何符合这个形状的表成立。它不要求 30 条 `ld` 的顺序。

没有碰到声明级的步数上限（5000 万步）。唯一一次耗尽的是一个 `grind` 调用自己的 400 万步，原因是上下文里假设太多，拆成单独的引理后解决。

## 前提

下面是定理 `Restores` 的全部前提，逐条对应它的陈述。

| 编号 | 前提 | 现有合约能否给出 |
| --- | --- | --- |
| P1 | `Inv mem k`；用到其中的 `Home`、`KernelMap` 和 `Shape` 的根页表号上界 | 能，由 `boot` 建立，`trap` 和 `reap` 保持 |
| P2 | `Entry mem k`；用到 SPP 为 0 | 能，来源同上 |
| P3 | 要恢复的任务 i 是活的（`Live`） | 能，由 `Resumable` 与 `AtTrap` 推出，这一步没有写成证明 |
| P4 | `t` 是任务表的第 i 项 | 能，任务号由 `Next::Run` 给出 |
| P5 | `strampoline` 是 4096 的倍数 | 不能，由链接脚本保证 |
| P6 | 表从页内偏移 `off` 开始，整段不出这一页 | 不能，由启动断言检查 |
| P7 | 那些物理地址处的指令就是表中的指令 | 不能，由生成器、汇编器、链接器以及没有代码改写内核 text 来保证 |
| P8 | 进入时 sstatus 的 SIE 为 0 | 不能，属于 A1 |
| P9 | TrapContext 页里 sstatus 的 SIE 为 0 | 不能。`UserMode` 只说 SPP 为 0。目前由胶水层和硬件陷入时清 SIE 保证（A1） |
| P10 | x10 等于 `TRAP_CONTEXT_BASE` | 不能，由 `trap_return` 设定 |
| P11 | x11 等于 `satp t.root` | 能，由 `kernel::satp` 的合约给出；传进 a1 靠 `trap_return` |

定理的初始状态 `entered` 还固定了五点，它们同样是前提：pc 在跳板页的 `off` 处，satp 是内核的，stvec 指向跳板，处于 S 态，没有过期的翻译。前四点靠胶水层，其中内核的 satp 值由 `kernel_satp` 的合约给出；最后一点靠上一次刷新（A3）。其余寄存器、sscratch、sepc 的初值任意。

模型和证明依赖 `Paging.antt` 的 `translate`、`satp`，`Space.antt` 的 `Space`、`KernelMap`，以及 `Isolation.antt` 的 `Inv`、`Entry`。页表项合法编码那条分支若改动 `translate` 或 `Shape`，这里要重新构建确认。

## 反例

四个改表的反例都已运行，都在 `trampoline-restore-returns-clause-restores` 失败，每次构建只报这一处错误：

| 反例 | 停在 `restores_by` 的哪项检查 |
| --- | --- |
| 不恢复 x7 | 表长是 39，不是 40 |
| x5 与 x6 的偏移对调 | 每条 `ld` 从自己的槽加载 |
| 去掉 `sfence.vma` | 表长是 39，不是 40 |
| x30 加载两次而 x31 没有加载 | x1、x3 到 x31 都被覆盖 |

运行时没有直接用 `scripts/mutants.sh`，而是用表里的表达式逐个生成改过的 `kernel/`，同步到构建主机后构建，再用该脚本的判定方法核对失败的目标。未改动的内核在同一处构建通过，用的是 Bazel 缓存里的证明结果。

四个反例都停在形状检查上，这本身不说明模型能识别错误。所以另外证明了两条关于模型的引理，它们已通过检查：

- `stale_load`：有过期翻译时，任何 `ld` 都不通过。去掉 `sfence.vma` 的表在第一条 `ld` 处停下。
- `sret_spp`：sstatus 的 SPP 为 1 时，`sret` 之后仍不在用户态。

SPP 来自 TrapContext 页，不在表里，所以没有改表的反例。主表 `mutants/kernel.tsv` 已有两个让 SPP 为 1 的反例，写明的目标是 `syscall-dispatch-returns-clause-context` 和 `kernel-load_task-returns-clause-initial`，它们破坏的正是定理的前提 `Entry`；本轮没有重跑。

## 未证明的假设

没有公理，没有 `proved = False`，没有跳过模块。上面的前提目前由胶水层满足，没有机器检查。

## 生成的汇编

QEMU 11.1.3 上，内核装入两份自写的汇编测试程序后正常启动、运行、关机，两份都报告寄存器正确。程序填写寄存器，做两次 `yield`，再空转一段时间后比较。x5、x10、x17 用作临时或系统调用寄存器，没有比较；空转期间是否发生了时钟中断没有单独确认。

机器码核对用一个临时脚本完成，脚本没有提交：从 ELF 的 `__restore` 到 `__trampoline_end` 取出 40 个字，解码后与 `.rt` 里的表逐条相等。解码器是自写的，本机的反汇编工具不支持 RISC-V。

中途发现一个问题：生成的汇编最初放在单独的 `global_asm!` 里，启动断言报告“`__alltraps` is not at the trampoline's start”。把它与 `trap.S` 合进同一个 `global_asm!` 后，顺序正确，启动通过。

## 数字

**证明耗时。** 改动后的增量构建 6.9 到 15.9 秒。未改动的内核冷启动是 29.4 秒；加入证明后的冷启动没有测，所以探针增加的耗时没有准确数字。

**代理墙钟。** 实际工作约 30 分钟，按各段起止时间估出，不含等待许可。其中证明从写陈述到通过约 10 分钟，第 6 次构建通过（第 1 次只检查模型）；之后加入两条关于模型的引理，又构建一次。

**token。** 用 `scripts/budget.py` 计量，相对 `3036bd1`：

| 部分 | token | 行 |
| --- | --- | --- |
| 模型 `Cpu.antt` | 984 | 101 |
| 定理陈述（`Trampoline.antt` 前部） | 673 | 50 |
| 引理（`Trampoline.antt` 其余） | 4951 | 293 |
| 指令表与合约 `trampoline.rt` | 524 | 80 |
| 生成器 `trampoline-asm` | 214 | 34 |
| 反例表 | 191 | 5 |
| `proofs/Lib.antt` | +67 | +8 |
| 其他代码（`specs/Lib.antt`、`lib.rt`、`main.rs`） | +44 | +8 |
| `trap.S` 与构建脚本 | −110 | −22 |

代码总数从 109587 变为 117044（上限 200000），其他从 9969 变为 10050（上限 20000）。

## 全做的重估

探针的代码增量是 7457 token。下面是在它之外还要加的部分，依据是探针的实测；写内存的部分没有实测，范围因此较宽。

| 部分 | token | 代理墙钟 | 依据 |
| --- | --- | --- | --- |
| `__alltraps` 的模型扩充（`sd`、`csrr`、`csrrw`、`jr`）、表和证明 | 4000 到 9000 | 0.7 到 2 小时 | 取指、翻译和归纳的引理可以复用；新的是内存随每步变化 |
| 两处写 stvec 移进跳板 | 500 到 2000 | 0.3 到 1 小时 | 指令少，但要改胶水层和 `trap_handler` 的入口 |
| 把前提接到内核合约上，改写 A2 和 A3 | 1500 到 4000 | 0.5 到 1.5 小时 | 要给 `Entry` 加上 SIE 为 0，已有的证明和反例跟着改 |
| 合计 | 6000 到 15000 | 1.5 到 4.5 小时 | |

最大的不确定处是 `__alltraps` 写 TrapContext 页：每次 `sd` 都改变内存，而后续取指还要查页表，需要证明写入不碰页表。`iso_trap_write` 预计可以复用，没有试过。

全做之后，可信边界里仍有：CPU 模型和它的简化、生成器、汇编器和链接器、跳板以外的胶水代码（包括 `trap_handler` 的序言）、启动断言，以及 A1 和 A10 的硬件与固件状态。

## 建议

技术上可行，代价也小，我倾向于值得做。收益是把 A2 里最危险的一段（跳板在 stvec 指向自己时不引发异常）从审阅变成证明；代价是可信边界里多出一个约 1000 token 的 CPU 模型，需要独立审阅。

有一点不依赖是否全做：`Entry` 可以加上“SIE 为 0”。跳板写回 sstatus 之后还要在 S 态执行 33 条指令，依赖这一位，而合约现在只覆盖 SPP。

## 接着做的步骤

1. 在正式 PR 的 CI 里运行参考检查器 ch2b、ch3b、ch4b、ch4。
2. 测一次加入证明后的冷启动。

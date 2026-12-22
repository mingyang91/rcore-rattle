# 跳板探针回报：`__restore` 的指令表、模型与生成的汇编

日期 2026-12-22，分支 `mingyang91/trampoline-probe`，起点 `3036bd1`。

## 结论

探针没有完成。可行性的关键问题，即“这张表能否在 CPU 模型上得到证明”，目前没有答案：CPU 模型已写出，但没有经过 Rattle 检查，证明和反例都没有开始。原因是执行环境的权限检查拦下了后续的远程验证构建，不是碰到了 Rattle 的限制。

已经走通的是另一半：指令表是 `.rt` 里的普通常量，Rattle 接受它，rt2rs 不改就能擦除它，宿主程序由擦除后的 `.rs` 生成汇编，内核用这段汇编启动并能正确往返用户态。

| 项 | 状态 | 说明 |
| --- | --- | --- |
| 1 指令表 | 做到 | `kernel/src/trampoline.rt`，枚举加 `[Instr; 40]`；`bazel build //kernel` 通过（这时还没有加入 CPU 模型） |
| 2 CPU 模型 | 部分做到 | `kernel/specs/Cpu.antt` 已写出，未经 Rattle 检查，可能连语法和类型都有错 |
| 3 证明 | 没做 | 没有证明文件 |
| 4 生成汇编 | 部分做到 | 生成、替换、启动、机器码核对都做了；参考检查器 ch2b、ch3b、ch4b、ch4 没有运行 |
| 5 反例 | 没做 | 依赖第 3 项 |

## 没有完成的原因

权限检查拦下两类操作，主人尚未决定是否放行：

1. 把 `kernel/` 同步到共用的 Linux 主机上本探针自己的目录，并在那里反复运行 `bazel build //kernel`。被拦之前在那里跑过两次构建。
2. 把已构建的用户测例和检查脚本从那台主机复制到本机运行。

协调者没有回答就已停止，运行系统答复由本 worker 自行决定。这个答复没有带来主人的许可，所以决定是两类操作都不执行，按现状回报。

## 主人的问题：汇编走 DSL 模型，再走真汇编

汇编在 rt2rs 之后生成。`tools/trampoline-asm/main.rs` 以 `#[path]` 引入 `target/gen/kernel/trampoline.rs`，与编进内核的是同一份文件，读取 `restore()` 的返回值并打印汇编。rt2rs 和往返检查都没有改动。

验证时走模型、部署时走真汇编，在这个结构里不需要条件编译：合约针对这张表，汇编由这张表打印。合约和证明这一半尚未写出。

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

## 需要另加的事实

以下来自阅读合约和写模型，尚未由证明确认，清单可能不全。

| 事实 | 现有合约能否给出 |
| --- | --- |
| TrapContext 页里 sstatus 的 SIE 为 0 | 不能。`UserMode` 只说 SPP 为 0。`Initial` 给出首次运行时该字段等于 `user_sstatus`，而 `boot` 对它也只要求 SPP 为 0。目前由胶水层和硬件陷入时清 SIE 保证（A1） |
| 进入 `__restore` 时 sstatus 的 SIE 为 0 | 不能，属于 A1 |
| `strampoline` 是 4096 的倍数 | 不能，由链接脚本保证；启动断言只检查 `__alltraps` 等于 `strampoline` |
| `__restore` 整段落在跳板页内 | 不能，由启动断言检查 |
| 进入时 a0、a1、pc、stvec 的值 | a1 由 `kernel::satp` 的合约给出，其余由 `trap_return` 设定，靠审阅 |
| 进入时 TLB 只含内核空间的当前翻译 | 部分。内核空间的翻译不变由 `trap` 和 `reap` 的 `isolated` 子句给出，上一次刷新由跳板完成（A3） |
| 该物理地址处的指令就是表中的指令 | 不能，由生成器、汇编器、链接器以及没有代码改写内核 text 来保证 |
| sepc 为偶数 | 在已读的合约里没有找到。硬件清掉最低位，所以结论应写成 `sepc = v - v % 2` |
| 根页表号小于 2^44 | 能，由 `Shape` 给出 |

`iso_trap_write` 等定义来自 `Isolation.antt`。模型目前只依赖 `Paging.antt` 的 `translate`；若页表项合法编码那条分支改变它，模型和将来的证明要跟着改。

## 未证明的假设

没有加入公理，也没有跳过检查。因为没有定理，上表各项目前只是待写进前提的条件。

## 生成的汇编

QEMU 11.1.3 上，内核装入两份自写的汇编测试程序后正常启动、运行、关机，两份都报告寄存器正确。程序填写寄存器，做两次 `yield`，再空转一段时间后比较。x5、x10、x17 用作临时或系统调用寄存器，没有比较；空转期间是否发生了时钟中断没有单独确认。

机器码核对用一个临时脚本完成，脚本没有提交：从 ELF 的 `__restore` 到 `__trampoline_end` 取出 40 个字，解码后与 `.rt` 里的表逐条相等。解码器是自写的，本机的反汇编工具不支持 RISC-V。

中途发现一个问题：生成的汇编最初放在单独的 `global_asm!` 里，启动断言报告“`__alltraps` is not at the trampoline's start”。把它与 `trap.S` 合进同一个 `global_asm!` 后，顺序正确，启动通过。

## 数字

- **步数上限：** 40 步是否碰到上限未知，因为没有推过任何一步。原计划是前 8 条和最后 2 条逐步推，中间 30 条 `ld` 用归纳，避免一次展开 40 层。
- **验证耗时：** 未改动的内核冷启动 29.4 秒，加入指令表后增量构建 15.7 秒，当时主机上还有别的构建在跑。证明增加的耗时未知。
- **代理墙钟：** 从 10:28 到 10:41，约 13 分钟。

用 `scripts/budget.py` 计量，相对 `3036bd1`：

| 部分 | token | 行 |
| --- | --- | --- |
| 模型 `Cpu.antt` | 984 | 101 |
| 指令表 `trampoline.rt` | 514 | 78 |
| 生成器 `trampoline-asm` | 214 | 34 |
| 证明、反例 | 0 | 0 |
| 其余代码改动 | +30 | |
| `trap.S` 与构建脚本 | −110 | |

代码总数从 109587 变为 111329，其他从 9969 变为 9859。

## 全做的重估

下面的数字是没有证明数据支撑的粗估。参照是 M4 单项证明约 8 到 17 分钟、每项几次到二十次验证。

| 部分 | token | 代理墙钟 |
| --- | --- | --- |
| 完成 `__restore` 的模型、证明和反例 | 2000 到 5000 | 0.7 到 2 小时 |
| `__alltraps`、两处写 stvec 移进跳板、替换 A2 和 A3 的相应前提 | 4000 到 10000 | 1.5 到 4 小时 |

最大的不确定处是带内存状态的符号执行在 AnTT 里的代价。`__restore` 只读内存；`__alltraps` 有 31 次以上写入，要另外证明写 TrapContext 页不改变页表，`iso_trap_write` 预计可以复用。

全做之后，可信边界里仍有：CPU 模型本身和它的简化、生成器、汇编器和链接器、`trap_return` 与 `trap_handler` 中跳板以外的代码、启动断言，以及 A1 和 A10 的硬件与固件状态。

## 建议

现在还不足以判断值不值得全做。建议放行验证构建，先完成 `__restore` 的证明，再按实测的 token 和步数决定是否做 `__alltraps`。

有一点不依赖证明结果：`Entry` 可以考虑加上“SIE 为 0”。跳板在写回 sstatus 之后还要在 S 态执行 33 条指令，这段时间不被中断打断依赖这一位，而合约现在只覆盖 SPP。

## 接着做的步骤

1. 对 `Cpu.antt` 运行 `bazel build //kernel`，修正错误。
2. 把定理写成 `restore()` 的 `ensures`，使反例的失败目标可以由 `scripts/mutants.sh` 点名。
3. 先推前几条指令，再对 30 条 `ld` 归纳。
4. 加入四个反例，运行参考检查器。

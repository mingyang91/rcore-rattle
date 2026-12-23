# 跳板在 Sail 的 RISC-V 模型上

2026-12-23。标“实测”的数字来自运行日志。

## 结论

跳板的两张指令表在 Sail 的 RISC-V 模型上也证明了，从入口的状态说到出口的状态，每一步都是 Sail 的 `try_step`。以前要相信手写的 CPU 模型 `Cpu.antt` 与真实 hart 一致；现在 S 态指令这一部分是定理，要相信的是 Sail 的模型，以及把它变成 AnTT 定义的几步（`TRUST.md` 的 A11、A14）。

证明分两层，都是建在内核之上的 crate。内核不依赖它们，也不载入 Sail 的译文。

| 层 | 内容 |
| --- | --- |
| `sail/step` | `Cpu.antt` 走一步，Sail 也走一步，结果一致（`sim`、`sim_sret`） |
| `sail/whole` | 内核的两张表从头跑到尾（`SailRestores`、`SailSaves`、`SailRound`），以及这些定理的前提能同时成立 |

`sail/whole` 的 `tables` 返回内核的常量 `ALLTRAPS` 和 `RESTORE`，没有抄表。

## 与内核里的定理对照

| `kernel/specs/Trampoline.antt` | Sail 上的结论 |
| --- | --- |
| `Restored`：x1 到 x31、`pc`、`satp`、用户态、`sscratch`、`stvec`、内存不变、`sstatus` | 都有，读自 Sail 的寄存器和内存 |
| `Restored`：旧翻译不再使用 | TLB 里只有任务页表走得出来的项 |
| `Filed`：页里的 x1 到 x31、`sstatus`、`sepc`，页外不变，`satp`、x2、`pc`、`stvec` | 都有 |
| `Filed`：偏移 272、280、288 处的内核字段 | 由结论里的 `Current` 给出 |
| `Saves`：`Current`、`NoTable` | 都有 |
| `Round`：页里存回陷入时的寄存器和 `pc`，`sstatus` 与恢复前相同 | 都有 |

Sail 上的定理还说明：跳板改动的寄存器之外，别的寄存器都不变；TrapContext 页以外的每个字节都不变；TLB 的不变式一直成立。它们的前提更多，因为 `Cpu.antt` 没有建模的硬件状态在这里要写出来。

## 没有说的

- 用户态任意指令做什么，仍是假设（A11 的 `Ran`）。
- 缺页等异常从用户指令到陷入入口的那一段，写成前提。`ecall` 和时钟中断的整步已经证明。
- 内核的 Rust 代码和胶水层在 Sail 上的运行。
- 缓存的旧翻译比 Sail 的 TLB 更多的 hart。`Cpu.antt` 的 `old` 和 `wrote` 按规范写，比 Sail 严，仍然管着这种情况。

## 它能发现什么

`Cpu.antt` 自己的引理挡得住模型里单独的一处写错。把模型和描述它的引理一起改错，内核照样通过，只有 Sail 会失败。`sail/mutants.tsv` 是这样的反例。

## 译文

Sail 的模型和 66 条定理是用 Lean 写的，在仓库 `mingyang91/rcore-rattle-sail`。那里写明了怎样从头生成译文。本仓库按 SHA-256 取译文的压缩包（6.1 MB）。换译文时改 `MODULE.bazel` 里的地址和哈希，Bazel 会从头检查新译文的证明。

译文里含有 lean-sail 的内容，它的上游没有许可证文件。权利人要求撤下时，`sail/` 就无法构建；内核的证明不受影响。

## 时间（实测，12 核）

| 情况 | 内核之外多花的时间 |
| --- | --- |
| 什么都没改，或只改函数体、注释 | 不到 1 秒 |
| 改了内核的规格或合约 | 8 到 11 秒 |
| 换了译文或工具链 | 另加约 64 秒检查译文 |

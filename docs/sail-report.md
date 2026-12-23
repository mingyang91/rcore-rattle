# 跳板在 Sail 的 RISC-V 模型上

2026-12-23。标“实测”的数字来自运行日志。

## 结论

跳板的两张指令表在 Sail 的 RISC-V 模型上也证明了，从入口的状态说到出口的状态，每一步都是 Sail 的 `try_step`。以前要相信手写的 CPU 模型 `Cpu.antt` 与真实 hart 一致；现在 S 态指令这一部分是定理，要相信的是 Sail 的模型，以及把它变成 AnTT 定义的几步（`TRUST.md` 的 A11、A14）。

证明分两层，都是建在内核之上的 crate。内核不依赖它们，也不载入 Sail 的译文。

| 层 | 内容 |
| --- | --- |
| `sail/step` | 在两张表用到的范围内，`Cpu.antt` 走一步，Sail 也走一步，结果一致（`sim`、`sim_sret`，前提 `Fits`） |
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
- 陷入。`SailRound` 把它写成前提 `TrapIn`。时钟中断的整步已经证明满足它，见证里用的就是它；`ecall` 的整步只在译文仓库里有 Lean 证明，这里没有引用；缺页等异常只证明了进入 Sail 的陷入处理之后的部分。
- 时钟和 M 态中断。定理里的运行是连续的 `try_step`，每一步从上一步留下的状态出发。Sail 自己的主循环在两步之间还会推进时钟，这份配置每两条指令一次，而两张表有 46 和 42 条指令；定理里的运行没有这一步。定理还要求运行期间没有任何要处理的中断，交给 M 态的也在内。真实 hart 上，SIE 为 0 时 S 态时钟中断不会被取，M 态中断由固件处理后原样返回（T2）；这是推理，不是定理。
- 两次穿过跳板之间。内核运行期间 TLB 的不变式怎样保持，没有定理；每次进入 `__restore` 时它是前提（A3）。
- `Cpu.antt` 里两张表没有用到的写法，例如用 `csrr` 读 `satp`（`Fits` 列出了范围）。
- 内核的 Rust 代码和胶水层在 Sail 上的运行。
- 缓存的旧翻译比 Sail 的 TLB 更多的 hart。`Cpu.antt` 的 `old` 和 `wrote` 按规范写，比 Sail 严，仍然管着这种情况。

## 公理

`sail/` 的证明用到三条公理，内核的证明一条也不用。`Prim.Axiom.lem`（排中）和 `Prim.Axiom.ac`（选择）由 AnTT 陈述；`ml.Base.Choice.eps`（每一层类型共用一个选择函数）由译文声明，用来表达 Lean 的 `Classical.choice`。三条主定理依赖 `lem` 和 `eps`；`ac` 只用来证明 `eps` 所说的函数存在。它们与 AnTT 相容没有证明，上游只说预期相容（A14）。

## 它能发现什么

`Cpu.antt` 自己的引理挡得住模型里单独的一处写错。把模型和描述它的引理一起改错，内核照样通过，只有 Sail 会失败。`sail/mutants.tsv` 有八条反例：五条是这样的，两条改的是 `sail/step` 自己，一条放宽 `sail/whole` 的前提（陷入入口只要求是 2 的倍数），在 `sail_saves` 上失败。把 `sail/whole` 的前提加强、使定理变弱的改动没有反例（已知缺口第 27 条）。

## 译文

Sail 的模型和 66 条定理是用 Lean 写的，在仓库 `mingyang91/rcore-rattle-sail`。那里写明了怎样从头生成译文。本仓库按 SHA-256 取译文的压缩包（6.1 MB）。换译文时改 `MODULE.bazel` 里的地址和哈希，Bazel 会从头检查新译文的证明。

译文里含有 lean-sail 的内容，它的上游没有许可证文件。权利人要求撤下时，`sail/` 就无法构建；内核的证明不受影响。

## 时间（实测，12 核）

| 情况 | 内核之外多花的时间 |
| --- | --- |
| 什么都没改，或只改函数体、注释 | 不到 1 秒 |
| 改了内核的规格或合约 | 8 到 11 秒 |
| 换了译文或工具链 | 另加约 64 秒检查译文 |

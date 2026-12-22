# 跳板报告：在 CPU 模型上证明 `__alltraps` 与 `__restore`，并由指令表生成汇编

日期 2026-12-22，PR 11。

跳板的两段汇编现在是两张指令表，`kernel/src/trampoline.rt` 的 `ALLTRAPS`（46 条）和 `RESTORE`（42 条）。Rattle 在 CPU 模型上证明了它们的行为，部署用的汇编由同一份表打印，CI 再反汇编最终映像与表逐条核对。没有公理，没有跳过的证明，内核对用户程序的行为不变。信任边界的变化见 `TRUST.md` 的 A1、A2、A3、A11、A12。

## 定理

三条定理是 `trampoline::code` 的合约，陈述在 `kernel/specs/Trampoline.antt` 的开头。

- `Restores`：从 `trap_return` 的跳转出发，`__restore` 没有异常地跑完；x1 到 x31 和 `pc` 取自 TrapContext 页，处于用户态和任务的地址空间，`sstatus` 是页里的值经 `sret` 之后的结果，`stvec` 指向跳板，内存不变。
- `Saves`：从用户态陷入出发，`__alltraps` 没有异常地跑完；x1 到 x31、`sstatus`、`sepc` 存进 TrapContext 页的正确位置，三个内核字段不变，页外的内存不变，这一页不是任何页表；结束时页表、栈和入口都是内核的，`stvec` 指向内核态陷入的入口，`Inv` 与 `Entry` 仍成立。
- `Round`：两段接起来。任务经 `__restore` 恢复，在用户态运行到 `Ran` 允许的任意状态 u，硬件陷入，再经 `__alltraps`；页里存的就是 u 的寄存器和 `pc`，`sstatus` 与恢复之前相同。

TrapContext 页另有四个字段，其中 `sstatus` 由 `__alltraps` 重写，新值来自硬件陷入，仍满足 `UserMode`；`kernel_satp`、`kernel_sp`、`trap_handler` 三个不变。

## 前提

| 前提 | 内容 | 由谁给出 |
| --- | --- | --- |
| `Current` | `Inv`、`Entry` 对内存成立，任务 i 是活的，t 是它在任务表里的项 | 证明：`boot`、`trap`、`reap` 的合约，`resumable_live` 从 `Resumable` 推出任务是活的；`Round` 的结论又给出下一次的 `Current`。模型的内存就是 HAL 的 `mem`（A4），恢复的任务号和两次调用之间内存不变靠胶水层（A3） |
| `Placed` | 两张表依次放在跳板所在的帧，不出这一帧 | CI 的反汇编核对，运行中不变（A12） |
| `Enters`：`pc`、a0、a1、a2 | 跳转目标和三个参数 | `trap_return`（A3）；a1 的值由 `kernel::satp` 的合约给出 |
| `Enters`：`satp` 是内核的，没有旧地址空间的翻译，处于 S 态 | 进入 `__restore` 时的状态 | 第一次由 `rust_main` 保证，之后由 `Saves` 的结论加上胶水层不改这些寄存器保证（A3） |
| `Enters`：SIE 为 0 | 进入 `__restore` 时没有中断 | A1；之后由 `Saves` 的结论加上胶水层不置位它保证 |
| `Ran` | 用户态能改什么 | 假设（A11） |
| `trap` | 硬件陷入做什么 | 假设（A11） |
| 模型本身 | S 态指令、地址翻译和 `sfence.vma` 的规则 | 假设（A11、T5），简化逐条写在 `Cpu.antt` 开头和 A11；固件留下的 TVM、TSR、`hstatus`、`senvcfg` 见 A10 和 A1 |

`Entry` 现在要求页里的 `sstatus` 中 SPP、SIE、FS、VS、UBE 为 0，UXL 为 2，所以这些位不再是前提。

`Enters` 不假定内核没有写过页表。规范说写 `satp` 不给页表的写入排序，所以两张表在写 `satp` 之前都先执行一条 `sfence.vma`，模型也要求它。`__alltraps` 只写 TrapContext 帧，用 `NoTable` 也能说明可以省去这一条；照样加上，模型就只需要一条规则，不必为它破例。

## 证明的做法

证明把一张表符号执行一遍（`traced`）：每个寄存器和页里的每个 u64 用一个名字表示，说明它来自开始时的哪个寄存器、槽或 CSR。引理 `sound` 说每个符号步就是模型的一步，`follow` 把它推到整张表。于是一张表做了什么由计算得出，真实的表和错误的表用的是同一套引理。证明没有碰到步数上限。

## `stvec`

写 `stvec` 的两条指令都在表里：`__restore` 的第一条把它指向跳板，`__alltraps` 的倒数第二条把它指向 `__kernel_trap`。后者的地址是陷入入口 `__trap_entry` 加 4，`entry.S` 把两个入口放在一起，`linker.ld` 的断言和核对脚本都检查这一点。这样不需要给 TrapContext 加字段，HAL 合约没有改。`trap_handler` 的序言不再落在 `stvec` 指向跳板的窗口里。

## 错误的表和状态

每一类错误有一条关于模型的引理，说明定理的结论为假，或执行停在某一步。引理在 `kernel/proofs/Lib.antt`，对满足前提的任何状态成立；通用部分在 `kernel/specs/Mistakes.antt`。

| 错误 | 引理 | 模型给出什么 | 条件 |
| --- | --- | --- | --- |
| `__restore` 不恢复 x7 | `restore_x7_lost` | 结论为假：x7 仍是原值 | x7 的原值与页里的值不同 |
| `__restore` 把 x5、x6 的偏移对调 | `restore_swapped` | 结论为假：x5 是 x6 的值 | 两个槽的值不同 |
| `__restore` 写 `satp` 之后没有 `sfence.vma` | `restore_no_fence` | 第一条 `ld` 不通过，整段没有终态 | 无 |
| `__restore` 写 `satp` 之前没有 `sfence.vma` | `restore_no_order` | 写 `satp` 不通过 | 此前可能写过页表 |
| `__restore` 把 a0 写进 `sstatus` | `restore_status_a0` | 结论为假：浮点单元被打开 | a0 与页里的值经 `sret` 后不同 |
| `__restore` 不写 `stvec` | `restore_no_stvec` | 结论为假 | 进入时 `stvec` 不是跳板 |
| 保存的 `sstatus` 中 SPP 为 1 | `restore_spp` | 结论为假：`sret` 之后仍在 S 态 | 无 |
| 保存的 `sstatus` 中 SIE 为 1 | `restore_sie` | 写回 `sstatus` 之后的一步不通过 | 无 |
| 进入时 SIE 为 1 | `stuck_first`（`Mistakes.antt`） | 第一条指令就不通过，两段都适用 | 无 |
| `__alltraps` 不保存 x7 | `alltraps_x7_lost` | 结论为假：槽里仍是旧值 | 旧值与 x7 不同 |
| `__alltraps` 把 x5、x6 的偏移对调 | `alltraps_swapped` | 结论为假 | x5 与 x6 不同 |
| `__alltraps` 写 `satp` 之后没有 `sfence.vma` | `alltraps_no_fence` | 结论为假：旧翻译仍可能被使用 | 无 |
| `__alltraps` 写 `satp` 之前没有 `sfence.vma` | `alltraps_no_order` | 写 `satp` 不通过 | 此前可能写过页表 |
| `__alltraps` 用用户栈指针覆盖 `kernel_sp` | `alltraps_over_stack` | 结论为假 | 用户的 x2 不是内核栈顶 |
| `__alltraps` 把 `stvec` 指向陷入入口本身 | `alltraps_wrong_stvec` | 结论为假 | 无 |

这些引理的前提能同时成立，依据是实例。除 `stuck_first` 外，每条引理旁边有一条同名加 `_here` 的引理，在一个具体的 hart 上（`Mistakes.antt` 的样例：内核和任务各一棵页表，具体的寄存器和页内容）没有剩余前提地得出同样的结果。`sample_restores` 和 `sample_saves` 说明真实的表在同一个 hart 上通过，所以失败来自表或状态的错误，而不是实例本身。`stuck_first` 只有一个前提，即 SIE 为 1。

样例满足的是 `Setting`，即证明对 hart 的要求。定理自己的前提 `Current` 要求一个满足 `Inv` 的完整内核状态，构造它成本高，没有做：这些前提能同时成立，目前靠推理和 QEMU 上的实际运行，没有机器检查过的例子。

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

## 反例

全表 155 条：`mutants/kernel.tsv` 115 条没有改动，`mutants/trampoline.tsv` 17 条（探针原有的 4 条改写后并入），`mutants/model.tsv` 23 条是新表。每条都必须在写明的目标上失败。

改表或改保存值的反例。改表的失败在符号执行的计算上：算出的末态与定理要求的不同，或某一步没有结果。定理的陈述也拒绝这样的表，这一点由上面的引理对每类错误单独证明。

| 反例 | 失败的目标 |
| --- | --- |
| `__restore` 不恢复 x7 | `restore_restores` |
| `__restore` 加载 x30 两次，不加载 x31 | `restore_restores` |
| `__restore` 对调 x5、x6 的偏移 | `restore_restores` |
| `__restore` 写 `satp` 之后没有 `sfence.vma` | `restore_restores` |
| `__restore` 不写 `stvec` | `restore_restores` |
| `__restore` 把 `sepc` 的值写进 `sstatus` | `restore_restores` |
| `__alltraps` 不保存 x7 | `alltraps_saves` |
| `__alltraps` 对调 x5、x6 的偏移 | `alltraps_saves` |
| `__alltraps` 不保存 `sepc` | `alltraps_saves` |
| `__alltraps` 写 `satp` 之后没有 `sfence.vma` | `alltraps_saves` |
| `__alltraps` 用用户栈指针覆盖 `kernel_sp` | `alltraps_saves` |
| `__alltraps` 把 `stvec` 指错 | `alltraps_saves` |
| `__restore` 写 `satp` 之前没有 `sfence.vma` | `restore_restores` |
| `__restore` 把 a0 写进 `sstatus` | `restore_restores` |
| `__alltraps` 写 `satp` 之前没有 `sfence.vma` | `alltraps_saves` |
| `load_task` 给 `sstatus` 置 SIE | `kernel-load_task-returns-clause-initial` |
| `load_task` 给 `sstatus` 置 FS | `kernel-load_task-returns-clause-initial` |

改 `kernel/specs/Cpu.antt` 的反例。真实的表在变宽的模型上多半仍能通过，所以要由关于模型的引理拦下。

| 改动 | 失败的目标 | 属于 |
| --- | --- | --- |
| `ld` 不查 R 位 | `denied` | 关于模型的引理 |
| `sd` 不查 W 位 | `denied` | 关于模型的引理 |
| 取指不查 X 位 | `denied` | 关于模型的引理 |
| S 态可以访问带 U 位的页 | `denied` | 关于模型的引理 |
| `ld` 查 X 位而不是 R 位 | `load_needs_r` | 关于模型的引理 |
| 非规范地址也翻译 | `not_canonical` | 关于模型的引理 |
| `ld`、`sd` 不查对齐 | `misaligned` | 关于模型的引理 |
| `sfence.vma` 不清除旧翻译 | `fence_clears` | 关于模型的引理 |
| 写 `satp` 不记录旧翻译 | `satp_stales` | 关于模型的引理 |
| 有旧翻译时照常访问数据 | `stale_place` | 关于模型的引理 |
| 有旧翻译时取指只看新地址空间 | `stale_fetch` | 关于模型的引理 |
| 两次写 `satp` 之间不要求 `sfence.vma` | `satp_refused` | 关于模型的引理 |
| SIE 为 1 时照常执行 | `sie_set` | 关于模型的引理 |
| `sret` 不看 SPP | `sret_spp` | 关于模型的引理 |
| `sret` 之后 SIE 不取 SPIE | `sret_status` | 关于模型的引理 |
| 陷入后 SIE 仍为 1 | `trap_undoes` | 关于模型的引理 |
| 陷入不查 `stvec` 的模式位 | `trap_vectored` | 关于模型的引理 |
| 用户态可以写没有 U 位的页 | `user_keeps` | 定理的证明 |
| `sepc` 保留最低位 | `assign_sound` | 定理的证明 |
| 接受 R 为 0、W 为 1 的页 | `denied` | 关于模型的引理 |
| 页表写入没有排序时也能写 `satp` | `satp_refused` | 关于模型的引理 |
| `sd` 不记录可能写过页表 | `store_unorders` | 关于模型的引理 |
| `sfence.vma` 不给页表写入排序 | `sound` | 定理的证明 |

全表在代码定稿的提交 `446db63` 上跑过（[运行 50985530736](https://github.com/mingyang91/rcore-rattle/actions/runs/50985530736)）：155 条全部在写明的目标上失败。上一次在 `444a91f` 上有一条没有在写明的目标上失败，它让 `ld` 改查 W 位。模型已经拒绝 R 为 0、W 为 1 的页，查 W 就包含了 R，这个改动没有把模型改宽，所以换成了查 X 位。

没有反例覆盖、只靠审阅的部分是模型没有建模的内容，逐条列在 A11 和 `Cpu.antt` 的开头，以及 `Ran` 里“用户态不改 S 态 CSR”这几项假设。

`scripts/mutants.sh` 作了两处扩展：能识别 `specs/` 里失败的引理；如果反例改动的那条声明自己通不过检查，就判为无效，这样语法或类型错误不会算作被拦下。对 `.rt` 文件不需要这项判断：Rattle 的 `theorem` 步骤先对源码做类型检查，出错就返回，之后才读 `specs/` 和 `proofs/`（上游 `compiler/cli/rattle/src/proofs.rt`），所以类型错误不会报在目标上。这一点读源码确认，没有用工具链实测。

## 陈述有没有漏掉什么

盲审发现，`Restored` 原先没有说 `sstatus`：把 `csrw sstatus, t0` 写成 `csrw sstatus, a0` 时，三条定理的陈述仍然成立，而用户态会带着打开的浮点单元运行。只有证明里的判定函数拦得住它。补上之后，我们用一个独立的 Python 模型检查还有没有同类缺口：对两张表各取全部单条指令的改动（改寄存器、偏移或 CSR，删除，插入，与下一条交换），比较陈述和判定函数的结果，陈述在 12 个随机状态上检验。

| 表 | 改动后的表 | 两者都接受 | 只有陈述接受 | 只有判定函数接受 |
| --- | --- | --- | --- | --- |
| `RESTORE` | 23,244 | 4,604 | 898 | 0 |
| `ALLTRAPS` | 25,406 | 8,836 | 897 | 0 |

只有陈述接受的表全部属于四种情况，末态都与真实的表一样满足要求：把 `satp` 读进随后被覆盖或不作要求的寄存器；重复写入 `sscratch` 已有的值，或把它读回 x2；用与 x2 相等的 a0 作基址；在最后一次写 `sstatus` 之前临时写入一个 SIE 为 0 的值。这项检查只覆盖单条指令的改动，脚本没有提交。复核的审阅者用自己的移植另外搜索了 213,274 张错表，包括交换任意两条、移动一条和随机改 2 到 4 处，24,341 张通过新陈述，没有发现有害的。两次搜索的限度相同：“拒绝”都有具体反例，“通过”只来自有限个随机状态，不是证明，结论也限于上述改动方式。`Saves` 没有说的内容是页内偏移 0 和 296 之后的字节、x2 以外的寄存器、`sscratch` 和 `sepc` 的末值，内核不使用它们。

## 生成与核对

`tools/trampoline-asm` 读取擦除后的表，打印整段跳板；手写的 `os/src/trap.S` 已删除。`scripts/check-trampoline.py` 直接从 `.rt` 源码读表，用 GNU objdump 反汇编最终的 ELF 逐条比较，还核对起点按页对齐、两段的位置、每条四字节、两个陷入入口的位置和跳转目标，确认 `code()` 原样返回这两张表，并确认跳板之外没有指令使用 gp 和 tp，也没有反汇编器认不出的指令。它不用生成器，也不用擦除后的代码。两个入口的对齐和间距另由 `linker.ld` 断言，`user_sstatus` 满足 `UserMode` 由 `rust_main` 在调用 `kernel::boot` 之前对实际传入的值断言。CI 的 `qemu` 工作流每次都运行它，并用一张改错一个偏移的表确认它会失败。

## 数字

| 项 | 读数 |
| --- | --- |
| 代码 token | 137,923，相对合入 main 后的基线 119,768 新增 18,155 |
| 其他 token | 14,200，基线 11,535 |
| 证明耗时（CI 冷启动的 `bazel build`） | 30.5 到 43.6 秒，随机器不同；合入前的 main 是 43.4 秒 |
| 手写的胶水层相对 main | `entry.S` +11 −3，`linker.ld` +4，`main.rs` +29 −25，`trap.S` −67 |

已知缺口见 `docs/m4-report.md` 末尾的表，第 2、3、9、17、18 条与跳板有关。

# M2 回报：页表的功能正确性

日期 2026-12-21。分支 `mingyang91/m2-page-table`，PR 3。工具链仍是社区构建的 `rattle-3237c1496`。

时间分两种记录：代理墙钟是从开始做这一项到它完成的时间（没有人参与编码）；机器墙钟是命令本身的耗时。M2 从 19:25 开始，20:06 提交全部代码，之后写文档。各项交织进行，下面的代理墙钟按提交时间和构建记录估出，误差在两三分钟以内。

## 总览

八项都通过。遇到一处 Rattle 的限制，按设计改动绕过了它，没有影响任何合约（见第 1 节）。两项预算都在 35% 以下。汇编和胶水层没有改动。

| 项 | 结果 | 代理墙钟 | 机器墙钟 | 代码 | 提交 |
| --- | --- | --- | --- | --- | --- |
| 1 HAL 的物理内存 ghost 模型 | 通过 | 约 14 分钟（含帧分配器） | 先在草稿 crate 里试 trait 的 ghost 成员，验证 13 秒 | `kernel/src/hal.rt`、`kernel/src/frame.rt` | `fa71588` |
| 2 探针的规格、树不变式和帧引理移进内核，删除 `probes/sv39` | 通过 | 计入第 4 项 | — | `kernel/specs/Paging.antt` | `036a308` |
| 3 `page_table` 改回普通 Rattle | 通过 | 计入第 4 项 | — | `kernel/src/page_table.rt` | `036a308` |
| 4 map、unmap、translate 的合约，树不变式保持 | 通过 | 约 26 分钟 | 冷启动验证 22 秒，改动 `page_table` 后重新验证 3.6 秒 | `kernel/src/page_table.rt`、`kernel/specs/Paging.antt`、`kernel/proofs/` | `036a308` |
| 5 空的中间页表立即回收 | 通过 | 计入第 4 项 | — | 同上 | `036a308` |
| 6 权限位进翻译结果，拒绝大页 | 通过 | 计入第 4 项 | — | 同上 | `036a308` |
| 7 反例 | 通过：35 个反例全部验证失败，其中 22 个是新的 | 约 3 分钟 | 35 个共 125 秒 | `mutants/kernel.tsv` | `036a308` |
| 8 QEMU 上启动并通过参考检查器 | 通过：ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16 | 约 2 分钟 | `scripts/run-qemu.sh` 全程 7.4 秒 | 无新代码 | `036a308` |

## 1. HAL 的物理内存模型

`Hal` 有了一个 ghost 成员 `mem: { Self → ℕ → ℕ }`，它是内核看到的物理内存：每个 8 字节对齐的物理地址上一个 u64，字节按小端排列。读写方法的合约用它表述：`read_u64` 返回 `mem` 在该地址的值；`write_u64`、`write_u8`、`zero_page` 分别按 `specs.paging` 的 `store`、`store_byte`、`clear` 改变 `mem`；`read_u8` 返回 `byte`；控制台、`time` 和定时器的调用不改变 `mem`。`copy_to` 和 `trap_context` 的合约不说 `mem` 之后是什么。

动手之前，我先在一个草稿 crate 里试了任务书里担心的那一点：带 `&mut self` 读写方法的 trait 能否有 ghost 成员。Rattle 可以表达，泛型函数的合约写 `H-Hal.mem h.old`，证明里写 `gen.H-Hal.mem`。草稿里的 `swap`（读两个地址再交叉写回）由默认策略自动证明。所以这一项没有碰到停止条件。rt2rs 补上了 trait 里的 ghost 成员 `ghost NAME: { .. };`，并把 `ensures { .. };` 擦除后剩下的 `;` 接回签名行，单元测试从 8 个增加到 9 个。

帧分配器 `frame.rt` 也改成了普通 Rattle，合约用 `specs.paging.taken fr f`（分配器是否已交出帧 `f`）表述：`alloc` 交出一个空闲帧并清零（`Took`），或者确认没有空闲帧（`Exhausted`）；`free` 收回一个已交出的帧；两者都不改变 `base` 和 `count`。这里碰到 Rattle 的一处限制：一个带不变式（ghost 字段）的类型，如果它的常量很大，Rattle 目前无法为这个常量生成证明。原文是 "no proof can be generated yet for a constant or a static with an invariant, whose value is recursive, very large or not just its fields"，触发它的是 `Frames::EMPTY` 里 32768 个元素的数组。我去掉了 ghost 不变式，改由字段类型给出界：`base` 改成 `u32`，所以每个帧号都小于 2^44；数组下标一律受 `min(count, 32768)` 限制。位图也从 512 个 u64 改成每帧一个 `bool`（32 KiB），这样合约讲的是列表元素，不必推理按位运算。两处改动都不影响任何合约的强度。

## 2、3. 规格移进内核，`page_table` 改回普通 Rattle

`kernel/specs/Paging.antt` 是分页的唯一规格：内存模型、分配器的 `taken`、PTE 字段（`valid`、`leaf`、`ppn`、`perm`）、三级下标、按表下标的走表（`t1`、`t0`、`walk`）和翻译 `translate`。M0 探针用的是 8 个帧的定长数组，这里换成了 HAL 的 `mem`，帧号不再有 8 的上限。探针里的帧引理在这里分成三组写入引理：写根表的一个槽、写第 1 级表的一个槽、写第 0 级表的一个槽，各自说明哪些走表不变。它们与代码合约用的是同一组定义，没有另建模型。`probes/sv39` 和它的反例表已删除，`scripts/mutants.sh` 和 `scripts/rt2rs-check.sh` 也只剩内核这一个 crate。

`page_table.rt` 去掉了 `#![dialect(Rust)]`，溢出和越界都成了证明目标。所有公开函数在入口检查 `root < 2^44`，所以槽地址的计算不会溢出。

## 4、5、6. 合约

合约的前提是树是"好"的，即 `Good mem fr root`。它包括三部分。第一是形状 `Shape`：每张表只有一条路径到达；各级表互不重叠，根不是任何下级表，第 1 级表不是任何路径的第 0 级表；没有大页。第二是 `NoEmpty`：根以下的每张表至少有一个有效项。第三是 `Covered`：每张表都是分配器已交出的帧。

调用 `map`、`unmap` 的地址空间代码还在 Rust 方言里，证明不了 `Good`，所以合约写成蕴含："若进入时树是好的，则……"。M3 会让内核为每个任务的根保持 `Good`。

- **`translate`**：根在 44 位以内时，结果等于 `specs.paging.translate`，即该页的 PPN 和权限 (R, W, X, U)；内存不变。
- **`map`**（`Mapped`）：成功时，该页原来没有映射，现在翻译为给定的 PPN 和权限；失败时没有任何翻译改变，分配器也没有任何帧改变，失败的原因只能是该页已映射、空闲帧不超过一个，或者参数不能构成叶子。无论成败，其他页（低 27 位不同）的翻译都不变，树仍是好的。分配器和树一起变化（`Tracked`）：分配器交出或收回的帧，恰好是树新增或失去的表；树新增或失去的表，也恰好是分配器交出或收回的帧。
- **`unmap`**（`Unmapped`）：返回该页原来的翻译，之后该页无翻译，其他页不变，树仍是好的，`Tracked` 同样成立。因为好树要求没有空表，这就证明了 unmap 后变空的第 0 级表和第 1 级表都被立即回收（主人 12-21 的决定）。"表为空"由 `is_empty` 判定，它的合约给出两个方向：返回真则 512 项全无效，返回假则给出一个有效项。被回收的帧不可达这一点，由解链引理的 `Loses` 给出：新树的表恰好是旧树的表去掉这一张。
- **权限与大页**：叶子 PTE 是 `leaf_pte p r`，其中 PPN 在第 10 位起，R、W、X、U 在第 1 到 4 位，并且置了 A 和 D 位，所以硬件永远不必写回 PTE（`TRUST.md` 的 A8）。`map` 拒绝 R、W、X 全为 0 的权限；走表时遇到第 2、1 级的叶子就不往下走，`map` 拒绝写在大页上，好树的不变式也规定没有大页。

代码的组织方式是这样：`map` 和 `unmap` 由小步骤组成，每一步是一次写入，带一条蕴含式合约，背后是 `Paging.antt` 里的一条引理。这些步骤是：把空表接到根下（`link_top`）、接到第 1 级表下（`link_mid`）、写第 0 级项（`put_leaf`）、从第 1 级表解下空表（`unlink_mid`）、从根解下空表（`unlink_top`）。`map` 按三种情况分给 `map_top`（两级表都缺）、`map_mid`（缺第 0 级表）和 `map_leaf`；`unmap` 的回收部分在 `prune` 里。`map_top` 先把需要的两帧都分配好，第二帧分不到时把第一帧还回去，所以失败时什么都不变。只在合约里用到的参数（`root`、`i`、`j` 等）都改成了 ghost 参数，取值写在 `Invariants.antt` 里，生成的 Rust 代码因此没有多余的参数。

手写证明的分量：`Paging.antt` 共 1,179 行，其中约 1,000 行是证明，主要是 6 条步骤引理、3 组写入引理和 8 条情况引理；`proofs/Lib.antt` 里每个步骤和每种情况各有一个几行的答案，只是把引理套到代码给出的事实上。默认策略独自证明了 `translate`、`new_root`、`destroy` 的全部目标，`unmap` 和 `prune` 的组合，`map` 的大部分失败分支，以及帧分配器（另外写了 3 个循环不变式）。这些引理在第一次检查时几乎都直接通过了，这说明按"一次写入一条引理"的切分方式，`grind` 处理得很好。

我先放进一个错误的引理，确认 specs 里的引理确实会被检查，它被拒绝并给出了反例值。

## 7. 反例

`scripts/mutants.sh` 套用 35 个反例，全部验证失败，共 125 秒。新增的 22 个覆盖帧分配器和页表：
- **帧分配器（5 个）**：不标记已交出、不清零、交出已用的帧、搜索漏掉空闲帧、释放后仍标记已用。
- **字段与走表（5 个）**：PPN 取错位、丢掉 U 位、下标少一位、第 0 级的指针被当作翻译、把大页当作下级表。
- **`map`（6 个）**：新表用无效 PTE 接入、叶子写进相邻槽、权限位错位、覆盖已有映射、写入不含 R、W、X 的叶子、失败时不还回新表。
- **`unmap`（6 个）**：不回收空表、第 1 级表未解链就释放、第 0 级表未解链就释放、解链后不释放、只有第 0 项有效的表被当作空表、返回值的两个字段交换。

"覆盖已有映射"这个反例让我发现最初的 `Mapped` 太弱：它没有说成功时该页原来没有映射。补上 `translate mo root vpn ≡ None` 之后，这个反例被拒绝了。去掉 `prune` 里任何一步的反例都被拒绝，这也确认了 `prune` 的自动证明确实依赖它的代码。

合约覆盖的范围要说清楚。A 和 D 位不在合约里：证明把叶子的值定为 `leaf_pte`，所以只从代码里去掉这两位会让证明失败；但若同时从 `leaf_pte` 里去掉，验证仍会通过。这一点记在 `TRUST.md` 的 A8，没有列为反例。`destroy` 只证明了内存安全，没有功能合约。

## 8. QEMU 与参考检查器

最终用的是 FEVM 上的系统 QEMU：`/usr/bin/qemu-system-riscv64`，QEMU 10.2.1（Debian 1:10.2.1+ds-1ubuntu3.4），`-bios default` 取系统 opensbi 包（1.8.1-1）的固件，横幅为 OpenSBI v1.8。`scripts/run-qemu.sh` 的结果是 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16。关机时仍有 84 个帧在用，正好是内核页表本身，和 M1 一样，说明 21 个任务的地址空间都已完整释放。内核栈实测最大深度从 616 字节变为 624 字节，已更新进 `TRUST.md`。

## 汇编与胶水层

没有改动。`os/src` 下的文件和 `scripts/build-kernel.sh` 中生成 `link_app.S` 的部分都与 main 相同：`Hal` trait 的方法签名没有变，ghost 成员和合约由 rt2rs 擦除。

## TRUST.md 的变化

A4 改写成 M2 的 HAL 合约，这些合约现在是公理。新增 A8：硬件不写页表。转写清单补上了 HAL 的内存模型，以及 `kernel/specs/Paging.antt` 里的 Sv39 翻译，并写明它与硬件的差别：本模型把第 2、1 级的叶子当作无翻译，好树没有这种叶子；翻译结果不含 G、A、D 位，也不检查 R = 0 且 W = 1 的保留编码。A6 照旧是前提，M2 没有动它，只更正了其中一句已经过时的描述（"HAL 还没有物理内存的模型"）。M2 的内存模型没能让 A6 顺手得证：`trap_context` 借出的引用与 `mem` 之间还没有关系，这需要 M3 给出。

## 预算读数（bca 2.6.0）

代码 45,215 / 200,000（22.6%）；其他 6,547 / 20,000（32.7%）。计数口径与 M1 相同，主人已确认，写在 `scripts/budget.py` 开头。

| 类别 | 文件与读数 | 小计 |
| --- | --- | --- |
| 代码：内核源码 | `page_table.rt` 3,978，`space.rt` 2,007，`kernel.rt` 1,324，`frame.rt` 1,000，`syscall.rt` 856，`sched.rt` 701，`elf.rt` 538，`hal.rt` 446，`fmt.rt` 426，`log.rt` 250，`config.rt` 88，`trap.rt` 77，`lib.rt` 58 | 11,749 |
| 代码：规格与证明 | `specs/Paging.antt` 21,370，`specs/Lib.antt` 936，`proofs/Lib.antt` 2,566，`proofs/Invariants.antt` 1,361 | 26,233 |
| 代码：胶水层 Rust | `os/src/main.rs` 1,521，`platform.rs` 733，`sbi.rs` 323 | 2,577 |
| 代码：rt2rs | `tools/rt2rs/src/main.rs` | 4,656 |
| 其他：汇编与链接脚本 | `os/src/entry.S` 90，`trap.S` 290，`linker.ld` 290 | 670 |
| 其他：脚本 | `budget.py` 1,439，`prefetch-bazel.py` 880，`fetch-toolchain.sh` 510，`build-user.sh` 350，`mutants.sh` 251，`rt2rs-check.sh` 195，`build-kernel.sh` 193，`run-qemu.sh` 97 | 3,915 |
| 其他：反例表 | `mutants/kernel.tsv` | 1,411 |
| 其他：CI 与构建配置 | 工作流 `budget.yml` 174、`qemu.yml` 143、`rt2rs.yml` 75；`MODULE.bazel` 34，`.bazelrc` 29，`.gitignore` 27，`kernel/BUILD.bazel` 23，`Cargo.toml` 18，`Cargo.lock` 14，`budget.toml` 9，`.bazelversion` 5 | 551 |

M2 的代码读数比 M1 多了 24,558，其中 21,370 是 `Paging.antt`。M0 的 sv39 探针（3,864）已删除。

## 按实测重估 M3 和 M4

M1 时我估计 M2 要 2 到 4 小时，实际代理墙钟约 41 分钟。原因和 M1 一样：把证明切成"一次写入一条引理"之后，每条引理的每一步都短到 `grind` 能直接完成，组合则交给 Rattle 生成的目标和默认策略。但这次规格和证明的分量明显变大了，一个模块的功能合约就用掉了约 2.5 万个 token。M3 和 M4 的估计因此主要看规格的形状。

M3（mmap、munmap、sbrk 的合约与地址空间隔离，用户缓冲区的翻译与权限，A6 改成合约）：1.5 到 3 小时，预算增加约 2.5 万到 4 万个代码 token。主要工作有四件。第一，`Kernel` 要带一个全局不变式：每个任务的根满足 `Good`；不同地址空间的表和数据帧两两不相交，也与内核映像不相交；所有这些帧都由分配器交出，而空闲帧不在任何地址空间里。这条不变式要从 `boot` 一直保持到每次陷入。第二，`map` 和 `unmap` 的合约还要补一条"只写本树的表和新分配的帧"，隔离性靠它从一棵树推到所有树。第三，`space.rt` 要从 Rust 方言改回普通 Rattle，`copy_to` 要有内存合约。第四，A6 要求 `trap_context` 与 `mem` 建立联系，例如把 TrapContext 页也放进模型。风险主要在第一件：跨 32 个任务的不相交性，是 M2 里没有出现过的量词结构。

M4（调度与系统调用分发的合约、ELF 解析的合约、反例补齐与 QEMU 对照）：1 到 2 小时，预算增加约 1 万到 2 万个代码 token。调度已有合约；分发要补每个系统调用写回 `a0` 的值；ELF 解析是有界的字节解析。

合计 2.5 到 5 小时。代码预算预计在 M4 结束时约 8 万到 11 万（40% 到 55%），其他预计约 8,000（40%），主要增长来自反例表，每个反例约 40 个 token。每个里程碑结束时内核仍须在 QEMU 上启动并通过检查器，CI 的 `qemu` 工作流在每个 PR 上检查这一点。

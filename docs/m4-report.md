# M4 回报：系统调用的返回值、用户内存的内容、ELF 装载，以及全实验总结

日期 2026-12-22。分支 `mingyang91/m4-syscalls-elf`，PR 5。工具链仍是社区构建的 `rattle-3237c1496`。

时间分两种记录：代理墙钟是从开始做这一项到它完成的时间（没有人参与编码）；机器墙钟是命令本身的耗时。M4 从 12-21 23:40 开始，12-22 00:53 提交全部代码，之后跑反例和 QEMU、写文档。各项交织进行，下面的代理墙钟按提交时间和构建记录估出，误差在两三分钟以内。M4 期间共跑了约 75 次内核验证，单次 5 到 40 秒；冷启动验证见第 6 节。

## 总览

原任务书的六项和两次补充的五项都通过。没有碰到 Rattle 表达不了的地方，也没有碰到步数上限。两项预算分别是 50.7% 和 44.7%，都低于 80% 的停止线。胶水层改了两个文件，见"汇编与胶水层"一节，已可审阅。

| 项 | 结果 | 代理墙钟 | 机器墙钟 | 代码 | 提交 |
| --- | --- | --- | --- | --- | --- |
| 1 胶水审阅 F1 到 F9 | 通过：F1、F2 改成合约，F3 到 F9 改文档和注释 | 约 12 分钟（F1、F2 7 分钟，文档 5 分钟） | 约 5 次验证，合计约 1 分钟 | `kernel/src/hal.rt`、`page_table.rt`、`space.rt`、`syscall.rt`、`kernel.rt`；`TRUST.md`；`os/src/main.rs` | `c900ade`、`0edae89` |
| 2 系统调用写回 a0 的值 | 通过 | 约 10 分钟 | 约 8 次验证，合计约 1 分钟 | `kernel/specs/Syscall.antt`、`kernel/src/syscall.rt` | `bd93d07` |
| 3 经翻译读写用户内存 | 通过 | 约 14 分钟（字节模型 4 分钟，`write_user` 写了什么 3 分钟，`get_time` 7 分钟） | 约 12 次验证，合计约 1.5 分钟 | `kernel/specs/Paging.antt`、`Space.antt`、`kernel/src/space.rt`、`syscall.rt` | `2851f19`、`dd5f62b`、`bd93d07` |
| 4 ELF 解析与装载内容 | 通过 | 约 17 分钟 | 约 20 次验证，合计约 2.5 分钟 | `kernel/specs/Elf.antt`、`kernel/src/elf.rt`、`loader.rt`、`Space.antt` | `cfbd73d` 到 `0379540` |
| 5 新合约的反例 | 通过：80 个反例全部在写明的目标上失败，其中 26 个是 M4 新增的 | 约 8 分钟 | 80 个共 637 秒 | `mutants/kernel.tsv` | `2851f19`、`bd93d07`、`a643946`、`73fc813`、`2c439a5` |
| 6 QEMU 与参考检查器，CI | 通过：ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16；CI 的三个工作流在 PR 5 上都通过 | 约 3 分钟 | `scripts/run-qemu.sh` 全程 5 秒（用户测例已构建） | 无新代码 | `0edae89` |
| 7 删死引理 | 通过：删 19 条；第 20 条 `lent_high` 已被 F1 的证明用到，保留 | 约 2 分钟 | 2 次验证 | `kernel/specs/` | `c82b42c` |
| 8 合并重复引理 | 通过：做了两对，其余没做，原因见第 8 节 | 约 3 分钟 | 1 次验证 | `Space.antt`、`Isolation.antt` | `157b02a` |
| 9 不泄漏帧推到地址空间层 | 通过 | 约 8 分钟 | 约 7 次验证 | `Space.antt`、`proofs/Lib.antt` | `a643946` |
| 10 反例写明必须失败的目标 | 通过 | 约 15 分钟 | 收集各反例的失败目标约 11 分钟；按目标检查全表 637 秒 | `scripts/mutants.sh`、`mutants/kernel.tsv` | `1e539e6` |
| 11 get_time 跨页写入 | 通过：合约覆盖，另有检查点引理和两个反例 | 约 8 分钟 | 2 次验证 | `Space.antt`、`Syscall.antt`、`space.rt`、`syscall.rt` | `2c439a5` |

## 1. 胶水审阅 F1 到 F9

**F1　HAL 的读方法。** `read_u64`、`read_u8` 要求读的帧不是 `lent`；`console_write_phys` 要求不跨页，也不读 `lent` 那一帧。调用点的证明义务这样完成：页表的读取（`read_entry`、`down_of`、`is_empty`、`leaf_at`、`prune`、`translate`）要求被读的表不是 `lent`，依据是新定义 `LentOff`（`lent` 不是这棵树的表），它由 `Lent` 推出（`lent_off`）；`map`、`unmap` 读第 0 级表的两个新目标用 `LentTab` 证明。用户缓冲区的读取（`trace` 的 `read_u8`、`print_user` 的 `console_write_phys`）用已有的 `user_not_lent`。`write_user` 的前提从 `LentHigh` 加强为 `Lent`，因为它在每轮循环里要先读页表。`reap` 要求 `lent ≡ None`，`destroy` 也要求，这样 `destroy` 读页表有了依据。SAFETY 注释和 A4 都改成"每个访问内存的方法"。反例：`trace` 经 HAL 读借出的 TrapContext 页、`write` 打印时越过页尾一个字节、`write` 一次打印跨页的缓冲区、`reap` 在有借出页时运行，都在对应的前提上失败。

**F2　`ctx` 的内核字段。** `dispatch` 和 `trap` 都加了 `ensures context`：`ctx` 的 `sstatus`、`kernel_satp`、`kernel_sp`、`trap_handler` 不变。A3 写明了胶水层依赖这四个字段。反例：系统调用置 SPP、系统调用把用户栈当内核栈、时钟陷入改写 `trap_handler`，都在 `context` 子句上失败。

**F3　`lent` 由胶水层在每次调用入口给定。** A3 写明：`boot` 和 `reap` 时为 `None`，`trap` 时为当前任务的帧；内核函数 `ensures` 里关于 `lent` 的部分只在一次调用内部使用。`reap` 的 `requires` 也写出了 `lent ≡ None`。

**F4　两次调用之间 `mem` 的变化。** A3 列出三种：`kernel::trap` 经 `&mut TrapContext` 的写入、跳板写 TrapContext 页、用户态经 U 页的写入，前两种引用 `iso_trap_write`，第三种引用 `step_low` 与 `iso_step`。A4 写明 `mem` 描述内核映像之后的帧区，其余地址的值合约不使用。

**F5　TLB 刷新。** A3 加了一句：跳板在每次写 `satp` 后执行不带参数的 `sfence.vma`，`rust_main` 打开分页时也执行，所有 `satp` 的 ASID 都是 0；"属于"一栏加上 T4。

**F6　SAFETY 注释。** 按审阅建议的写法改成 4 行，讲清指针有效（页对齐、在帧区内、已初始化、没有别的 Rust 引用）、不别名（`lent` 与 A4）、陷入不嵌套（A1、A2），以及 `ctx` 在 `kernel::trap` 之后不再使用。胶水登记表里 `main.rs` 的行数改为 252。

**F7　Sv39 合规地址。** 转写清单写明：合规地址（第 63 到 39 位等于第 38 位）的翻译只取决于页号的低 27 位，其余地址引起缺页；模型对所有页号都取低 27 位，比硬件多给出翻译，所以硬件完成的每次访问，翻译都等于模型在同一页号上的翻译。

**F8　`requires` 注明出处。** `boot`、`trap`、`reap` 的文档注释和 `LentCurrent` 的注释都写上了 "TRUST.md A3"。

**F9　单 hart。** 新增 A9：只有启动 hart 进入内核，胶水层不调用 SBI HSM，`run-qemu.sh` 不给 `-smp`。

**审阅末尾三处"无法判断"。** 第一处，Rattle 对 `&mut` 的建模：从生成的已知事实看，`&mut` 参数是一对值 `old` 和 `new`，`new` 是借用结束时（对参数来说就是函数返回时）的值，例如 `trap` 的目标里 `args.ctx.new` 由 `end-ctx` 给出；`trap_context` 返回的引用也有自己的 `old` 和 `new`，`new` 在借用结束处确定（`load_task` 里的 `end-ctx`），而 HAL 的 `mem` 在这次调用之后的值只由 `trap_context` 的 `ensures` 给出，经这个引用的写入不进 `mem`。这与 A4 的表述一致：`mem` 与借出的那一帧在借用期间脱钩，而那一帧不是任何页表。第二处，LTO：`scripts/build-kernel.sh` 用 `rustc -O` 分别编译两个 crate，没有 `-C lto`；但内核的入口 `boot`、`trap`、`reap` 都对 `H: Hal` 泛型，它们在胶水 crate 里单态化，所以内核代码和胶水代码实际上在同一个代码生成单元里，内联会发生。F1 修好以后，这一点不再影响结论。第三处，Tree Borrows 对受保护引用遇到外来读的处理，我没有查清；F1 修好以后，按合约内核不经 HAL 读借出的帧，这个问题也就不再出现。

## 2. 系统调用写回 a0 的值

`kernel/specs/Syscall.antt` 的 `Answer` 说明每个系统调用写回 a0 的值 `r`，`dispatch` 的 `answer` 子句保证：`exit` 返回 `Exit`；`yield` 返回 `Yield`，a0 写 0；其余调用返回 `Resume`，a0 写 `r`，`sepc` 加 4。`r` 的含义是：`write` 在 fd 为 1 且整个缓冲区都经检查是用户可读时返回长度，否则 −1；`get_time` 成功返回 0 并写入 `TimeVal`，否则 −1；`trace` 由 `Traced` 给出（读请求返回读到的字节并说明那一页是用户可读的，写请求返回 0 并说明写入的字节，计数请求返回包括这一次在内的调用次数，`id ≥ 500` 或请求号大于 2 时 −1）；`mmap` 和 `munmap` 成功返回 0 并给出映射的变化，失败返回 −1 且没有翻译改变；`sbrk` 由 `Sbrk` 给出（成功返回旧断点，新断点等于旧断点加上 a0 低 32 位里的 i32，不低于堆底，堆页按 R、W、U 映射或撤销；失败返回 −1，断点和翻译都不变）；其他调用号返回 −1。

为了让 `sbrk` 的参数在合约里可以表述，`sbrk` 改为接收 a0 本身，在函数里用 u64 运算解释低 32 位的 i32，不再用 `as i32` 转换；行为不变。`dispatch` 的 `answer` 子句和 `sbrk` 的 `answer` 子句都由默认策略证明。

## 3. 经翻译读写用户内存

先小范围试了表述方式，第一版就能用，没有碰到步数上限。关键是字节模型：M2 的 `byte` 用 `mem (a − a % 8) / 2^(8·(a % 8)) % 256` 定义，证明"写一个字节、其余字节不变"需要非线性算术。M4 把它改成按字节递归的 `octet w k`（`w` 的第 `k` 个字节）和 `put w k v`（把第 `k` 个字节换成 `v`），`store_byte` 用 `put` 定义。三条引理 `octet_put_same`、`octet_put_other`、`octet_zero` 各自几行就由 `grind` 证明，之后的字节推理只用 `byte_store_same`、`byte_store_other`、`byte_clear`。

用户内存的内容用 `UserByte m r va x` 表述：用户地址 `va` 所在的页映射到某一帧，这一帧在 `va` 的页内偏移处的字节是 `x`。`write_user` 的合约新增两条：成功时缓冲区的每个字节都在对应的用户地址上（`UserBytes`），以及除了缓冲区各地址经翻译得到的物理字节之外，内存的每个字节都不变（`OnlyBytes`，第 11 项要求的"其余字节不变"，按字节而不是按帧）。

`get_time` 的合约是：成功时 a0 为 0，用户地址 `ts` 起的 16 个字节是 `TimeVal`，即秒数和微秒数两个小端 u64，微秒数是调用开始时 `time` CSR 的值除以 10（10 MHz）；而且只改这 16 个字节。HAL 为此加了 ghost 成员 `clock`，`time` 返回它（A4）。`get_time` 的循环原先每轮按 `8 * i` 右移，现在改成每轮取最低字节再右移 8 位，循环不变式因此只说"已写的字节是原值的前 `i` 个字节，剩下的值是原值从第 `i` 个字节起的部分"，不需要乘方的算术。

## 4. ELF 解析与装载内容

`kernel/specs/Elf.antt` 用 `le d at n`（文件 `d` 从 `at` 起 `n` 个字节的小端数）表述字段。`elf.rt` 的合约是：`le` 返回的值就是 `le d at n`，返回 `None` 当且仅当越界；`entry` 成功时文件头合法（魔数、64 位、小端、RISC-V）且返回入口字段；`segment_count` 返回程序头数；`segment` 成功时 `SegmentAt d i s`（程序头 `i` 是可装载段，各字段等于文件里的值，文件字节都在文件里，文件大小不超过内存大小），返回 `None` 时没有这样的段。为了让这两个方向都成立，代码有三处改动：`le` 改成从最高字节往下累加，循环不变式因此是线性的；`segment` 先检查文件至少有 64 字节的文件头，规格 `SegmentAt` 也要求这一点；`map_segments` 在读不到程序头数时装载失败，原先把它当作 0。`PF_*` 和段的 `flags` 改成 u64，免去一次转换。

装载器的合约是：`load` 成功时，入口等于文件头里的入口字段，并且对每个 `k < 程序头数` 和每个满足 `SegmentAt d k s` 的段 `s`，`Loaded mem root d s` 成立。`Loaded` 说三件事：段的末尾不超过 2^38；文件字节 `j < filesz` 都在用户地址 `vaddr + j` 上；段的各页里，文件字节之外的每个字节都是 0（这包括 `.bss` 部分，以及第一页在 `vaddr` 之前、最后一页在段尾之后的部分）。

证明分四层。`copy_segment` 原先经 `copy_to` 按页成块复制，现在改成逐字节 `write_u8`，合约 `Copied` 说文件字节已到位，`Outwith` 说范围外的字节不变；HAL 因此删去了 `copy_to`，胶水层少了一个 `unsafe` 方法。`map_fresh` 新增 `Grows`（原先映射的页仍映射同一帧，帧里的内容不变）和 `Zeroed`（新映射的页都指向已清零的帧）。`map_segment` 由这两者加上 `Copied`、`Outwith` 推出 `Loaded`，并推出 `Kept`（原先映射的页及其字节不变）。`map_segments` 的循环不变式说前 `i` 个程序头里的每个可装载段都已到位；后面的段用 `Kept` 保住前面的段；同一个程序头下标只能对应一个段（`segment_same`）。`fill` 再映射栈和 TrapContext 页，用 `Grows` 推出的 `Kept` 保住所有段。

## 5. 反例

见第 10 节的表。M4 新增 26 个：F1、F2 各 3 个，系统调用返回值 6 个，不泄漏帧 3 个，ELF 与装载 8 个，`reap` 的 `lent` 1 个，跨页写入 2 个；另替换了 2 个旧反例。

## 6. QEMU 与参考检查器

FEVM 上的系统 QEMU 10.2.1，`-bios default` 取 OpenSBI 1.8.1，与 M3 相同。`scripts/run-qemu.sh` 的结果是 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16。关机时仍有 84 个帧在用，正好是内核页表本身。内核栈实测最大深度从 640 字节变为 776 字节，已更新进 `TRUST.md`；增加的原因可能是逐字节复制和新的 `le` 循环，我没有逐函数测量。`scripts/rt2rs-check.sh` 通过。冷启动验证（`bazel clean` 之后，Bazel 的下载缓存仍在）10.5 秒。CI 的三个工作流在 PR 5 上都通过：qemu 54 秒、rt2rs 8 秒、budget 6 秒。

## 7. 删死引理

审阅列了 20 条。先删一条构建通过，确认 `auto` 只用 `default_tactic` 里登记的引理，然后全删。实际删了 19 条：Paging 6 条（`noempty_fill`、`prune_keep_ok`、`prune_mid_ok`、`writes_same`、`writes_prune_mid`、`writes_prune_both`），Space 9 条（`lent_taken`、`map_fresh_init`、`map_fresh_done`、`unmap_fresh_init`、`unmap_fresh_done`、`write_init`、`writes_widen`、`space_empty`、`high_kernel_map`），Isolation 4 条（`free_unowned`、`image_unowned`、`home_lent`、`iso_empty`）。审阅列的 Space 第 10 条 `lent_high` 在 M4 开始时已被 F1 的证明用到（`write_user` 的 `write_u8` 前提），所以保留。代码读数从 93,733 降到 91,081，减少 2,652。

审阅指出，M3 回报第 1 节把 `home_lent` 和 `iso_empty` 写成 `trap` 和 `boot` 的依据，这不准确：`trap` 调用 `dispatch` 的前提和启动循环的不变式都由默认策略直接证明，这两条引理没有被任何目标用到，M4 删去了它们。M3 回报第 4 节"引理 `home_lent` 从不变式推出这一帧满足 `Lent`"这句话说的事实仍然成立，但证明里起作用的是默认策略，而不是这条引理。

## 8. 合并重复引理

做了两对。`space_kept` 与 `space_fresh` 合并成通用的 `space_unread`（树的表没被写、分配器保留这个空间拥有的帧，则仍是空间、拥有的帧不增加、翻译不变），两者各剩一行适配。`local_frame_write` 与 `local_of_low` 合并成 `local_data`（写入只落在本空间的数据帧上，前提记作 `DataWrites`），`local_of_low` 剩三行，`local_frame_write` 删去，`iso_trap_write` 直接用 `local_data`。代码读数从 91,081 降到 90,450，减少 631，比审阅估计的 800 少，因为 `space_unread` 要多带一个"分配器保留拥有的帧"的前提。

其余没做，原因逐条如下。通用的 Space 保持引理：第 9 项给 `Local` 加了 `Balanced` 分量，那几条引理的形状都变了，在形状稳定之前再抽一层，收益不确定。`put_leaf_ok` 与 `unread_by` 共用 Shape 重建：审阅估计约 500，属于 M2 的页表证明，M4 没有改动那部分，我没有冒改动已稳定证明的风险。`trap` 的 `others` 并入 `isolated`：Rattle 为每个子句各生成一个目标，合并成一个子句后答案仍要写出同样的五路分支，节省主要来自少写一次 `iso_step` 的调用，约 450，我把时间优先给了新合约。装载器的重复目标：Rattle 按返回点生成目标，要合并就得改代码只留一个返回点，这会让 `fill` 的可读性变差。隐式参数：抽查 `local_chain4` 的经验表明帧参数推断不出来，逐处试验的成本高于收益。

## 9. 不泄漏帧推到地址空间层

`Local` 拆成两部分：原来的六个分量改名为 `Touch`（改动只限于这个空间），新增 `Balanced`：这个空间原来拥有的帧，要么仍归它所有，要么已经还给分配器；分配器新交出的帧都归这个空间所有。`Local` 是两者之和，所以 `Step`、`MapFreshPost`、`UnmapFreshPost`，以及 mmap、munmap、sbrk 和所有系统调用的合约都自动包含了它。证明的主要变化是：`local_took`、`local_unmap`、`local_free` 只给出 `Touch`，`Balanced` 在 `map_fresh` 和 `unmap_fresh` 的每一步补上，页表层的 `Tracked` 第 0、3 分量（审阅第 4 节说下游没有用到的那两个）在这里被用上了。反例：munmap 和收缩的 sbrk 撤销映射却不释放帧、mmap 映射失败后不还回帧、mmap 多拿一个帧却不映射，都被拒绝。

## 10. 反例写明必须失败的目标

`mutants/kernel.tsv` 加了一列，写这个反例必须失败的目标。`scripts/mutants.sh` 从构建输出里收集两类失败：Rattle 报告没证出来的目标（"`函数` has goals …"之后的每个 `goal 名字`），以及 `proofs/` 里不再通过检查的答案或循环不变式（按错误所在行找到它所在的声明）。写明的目标不在其中时，这个反例算作失败。全表 80 个反例都在写明的目标上失败，共 637 秒。我还用一个故意写错目标的反例确认脚本会报错：第一版脚本在没有手写答案失败时，因为 `pipefail` 下一个空的 `grep` 返回非零而跳过了比对，把写错的目标也当作通过；修正后这个反例按预期报 `WRONG GOAL`，写对目标的同一个反例通过。

收集时有 58 个反例落在 Rattle 报告的未证目标上，写明的目标都是合约子句或调用前提。另外 22 个落在手写答案或循环不变式上，我逐个看了失败的原因，分成三类。

第一类是语义不符，共 15 个：答案里的某一步不再成立。例如要求的权限从 W 变成 R（"写缓冲区时只检查 R""只在第一页检查 W"），`grind` 找不到证明（"`trace` 多算一次调用""`get_time` 把秒写成微秒""字段的字节读错位置"），或者推出的值与合约要求的值不同（"叶子的权限位错位""第二页按第一页的帧连续写""段的清零尾部没有映射"）。这些答案证明的就是对应的合约子句或循环不变式，所以写明的目标就是这个答案。

第二类是答案引用的事实因为代码改动而消失（Rattle 报 "has no field"），共 6 个："map 覆盖已映射的页""失败时不还回新表""unmap 不回收空表""不检查用户栈是否超出用户内存""munmap 和收缩的 sbrk 不释放帧""mmap 映射失败后不还回帧"。它们仍然有效，因为对应的合约子句本身不成立，换一个证明也证不出来：覆盖已映射的页违反 `mapped` 里"原来没有映射"；不还回新表违反失败时的 `SameTaken`；不回收空表违反 `Good` 的 `NoEmpty`；不检查栈顶时栈页可能落在 2^26 以上并带 U 位，违反 `nouser`；后两个不释放帧，违反 `Balanced`。

第三类是 ghost 参数的取值失效，共 1 个："第 1 级表还在根上就被释放"删掉了 `unlink_top` 调用，`Invariants.antt` 里给 `prune` 的 ghost 记录引用了这次调用，所以失败在 `page_table-prune` 这条记录上。合约同样不成立：根仍指向已释放的帧，违反 `Good` 的 `Covered`。

调整过的反例有四个。"`get_time` 把用户地址当物理地址写"原来用 `copy_to`，M4 删去了 `copy_to`，改为直接 `write_u8(ts, …)`，现在失败在 `only` 子句上。"mmap 多拿一个帧却不映射"原来在循环里多分配一次，只让下一次分配的前提证不出来，那是证明能力而不是合约的问题；现在改成循环结束后多分配一次，失败在 `post` 子句（`Balanced`）上。"munmap 检查 U 时把 99 当 0"在 M3 已换成"检查 R 而不是 U"。"reap 在有借出页时运行"原来的 sed 表达式跨行，GNU sed 不会匹配，现在改成按 `reap` 的行范围替换，失败在 `destroy` 的前提上。

## 11. get_time 跨页写入

`write_user` 和 `get_time` 的合约是按字节、按各自页的翻译表述的，所以跨页的情形已经包含在内：`TimeVal` 的每个字节 `ts + k` 都落在 `(ts + k) / 4096` 那一页映射的帧里，偏移是 `(ts + k) % 4096`，两页映射到哪两个帧、是否相邻都不要紧；`OnlyBytes` 说其余每个字节都不变。为了把这个检查点写成可以核对的形式，`Syscall.antt` 里有一条引理 `timeval_split`：若 `ts % 4096 = 4090`，第一页映射到帧 `f1`，下一页映射到帧 `f2`，`TimeVal` 成立，则 `f1` 的偏移 4090 到 4095 是秒数的第 0 到 5 字节，`f2` 的偏移 0、1 是秒数的第 6、7 字节，偏移 2 到 9 是微秒数的 8 个字节。它对任意 `f1`、`f2` 成立，所以包括不相邻的情形。两个反例"跨页时第二页按第一页的帧连续写"和"只在第一页检查 W"都被拒绝。

QEMU 用例没有构造这个情形：参考测例不调用跨页的 `get_time`，要构造就得改动固定提交号的参考测例或另写一个用户程序并加入构建，我判断不划算。宿主测试也没有：内核 crate 只编到 riscv 目标，没有宿主上的 HAL 实现。

## 汇编与胶水层

改了两个文件，已可审阅：

- `os/src/main.rs`：`trap_handler` 的 SAFETY 注释从 2 行改为 4 行（F6），文件 252 行。
- `os/src/platform.rs`：删去 `copy_to` 的实现（7 行，含一个 `unsafe` 块），文件 112 行。

其余 `os/src` 文件和 `scripts/build-kernel.sh` 中生成 `link_app.S` 的部分都与 main 相同。`Hal` trait 的签名有两处变化：删去 `copy_to`；新增的 ghost 成员 `clock` 和新的 `requires` 由 rt2rs 擦除，不影响胶水层。

## TRUST.md 的变化

- **A3**：`lent` 由胶水层在每次调用入口给定（F3）；`reap` 时没有借出的页；两次调用之间 `mem` 的三种变化及其依据（F4）；跳板依赖 `ctx` 的四个字段，`trap` 的 `context` 子句保证它们不变（F2）；`sfence.vma` 与 ASID（F5），"属于"一栏加上 T4。
- **A4**：`mem` 只描述帧区（F4）；每个访问内存的方法都要求它访问的帧不是 `lent`，`console_write_phys` 还要求不跨页（F1）；`copy_to` 删去；新增 ghost 成员 `clock`，`time` 返回它；`read_u8` 返回字节的定义改用 `octet`。
- **A9**（新增）：只有启动 hart 进入内核（F9）。
- **转写清单**：Sv39 合规地址的说明（F7）；ELF 字段的偏移逐个列出，并加上文件头 64 字节；新增一行，列出系统调用写回 a0 的值和 `TimeVal` 的布局。
- **胶水登记表**：`main.rs` 252 行，`platform.rs` 112 行。
- 内核栈的实测深度加上 M4 的 776 字节。

## 预算读数（bca 2.6.0）

代码 101,368 / 200,000（50.7%）；其他 8,943 / 20,000（44.7%）。计数口径与前几个里程碑相同。删减前后：M4 开始时代码 87,551；删死引理之前（系统调用合约写完时）93,733；删死引理之后 91,081（−2,652）；合并两对引理之后 90,450（−631）；之后的新合约使读数升到 101,368。

| 类别 | 文件与读数 | 小计 |
| --- | --- | --- |
| 代码：内核源码 | `page_table.rt` 5,327，`space.rt` 3,529，`loader.rt` 2,085，`syscall.rt` 1,995，`kernel.rt` 1,967，`frame.rt` 1,110，`elf.rt` 724，`sched.rt` 730，`hal.rt` 688，`fmt.rt` 426，`log.rt` 288，`config.rt` 88，`trap.rt` 77，`lib.rt` 62 | 19,096 |
| 代码：规格与证明 | `specs/Space.antt` 23,425，`specs/Paging.antt` 22,542，`specs/Isolation.antt` 4,522，`specs/Syscall.antt` 1,388，`specs/Elf.antt` 951，`specs/Lib.antt` 992，`proofs/Lib.antt` 17,634，`proofs/Invariants.antt` 3,649 | 75,103 |
| 代码：胶水层 Rust | `os/src/main.rs` 1,521，`platform.rs` 669，`sbi.rs` 323 | 2,513 |
| 代码：rt2rs | `tools/rt2rs/src/main.rs` | 4,656 |
| 其他：汇编与链接脚本 | 与 M3 相同 | 670 |
| 其他：脚本 | `budget.py` 1,439，`prefetch-bazel.py` 880，`fetch-toolchain.sh` 510，`mutants.sh` 382，`build-user.sh` 350，`rt2rs-check.sh` 195，`build-kernel.sh` 193，`run-qemu.sh` 97 | 4,046 |
| 其他：反例表 | `mutants/kernel.tsv` | 3,676 |
| 其他：CI 与构建配置 | 与 M3 相同 | 551 |

M4 的代码读数比 M3 多 13,817，其中 `Space.antt` 增加 6,053（字节内容、`Balanced`、`Kept` 与装载），`proofs/Lib.antt` 增加 4,730。其他读数多 1,499，其中反例表 1,368（新增反例和目标列），`mutants.sh` 131。

## 审阅修订

PR 5 的胶水审阅（对象是提交 `656a7fb`）列了 F1 到 F7。主人 12-22 决定修 F1 到 F6，F7（把 `lent` 做成运行时检查）不做。本轮从 12-22 06:30 开始，06:40 提交全部代码，之后在 FEVM 上跑反例、QEMU 和冷启动验证。

**F1　四个内核字段的合约。** 审阅指出，跳板依赖 TrapContext 页里的 `sstatus`、`kernel_satp`、`kernel_sp`、`trap_handler`，而合约只保证当前任务在自己的 `trap` 里不改它们；`load_task` 写下的初值和经过 `reap` 时的保持都没有合约。按审阅的第 1 种改法，这一点现在由合约证明：

- `kernel/specs/Isolation.antt` 新增 `Saved`：帧 `f` 的偏移 256 处的 `sstatus` 满足给定的条件，偏移 272、280、288 处分别是内核根的 `satp`、`kernel_stack_top` 和 `trap_handler`。`Entry` 要求每个活任务的页满足 `Saved`，其中 `sstatus` 的条件是 `UserMode`（SPP 位为 0）；`Initial` 要求 `sstatus` 就是 `user_sstatus`。`page_table::token` 补了合约，结果等于规格里的 `satp`。
- HAL 的 `trap_context` 补了一条 ensures：借用结束时，这一帧的四个偏移处就是返回引用最终的四个字段值。Rattle 接受在 ensures 里引用返回的 `&mut` 的最终值，生成的已知事实里这个值由 `end-ctx` 给出，所以 `load_task` 能证明它写下的值确实到了 `mem` 里。A4 相应地写上了这一点。
- `boot` 要求 `UserMode m.user_sstatus`（`rust_main` 清了 SPP，属于 A3），保证返回时 `Initial` 与 `Entry` 都成立；`load_task` 要求并保持 `Initial`（引理 `saved_fresh`、`saved_admit`：装载只写原先空闲的帧，新任务的帧原先空闲，所以不是任何活任务的帧）；`trap` 要求 `Entry`，它的新 `entry` 子句说，任何与返回时的 `mem` 只在当前任务的帧上不同、而这一帧的四个字段满足 `Entry` 的内存，都满足 `Inv` 与 `Entry`（引理 `trap_entry`，它还用到其他活任务的帧归各自的空间所有，`trap` 不碰它们）；`context` 子句加上了 `k.new.machine ≡ k.old.machine`；`reap` 要求 `Entry`，新的 `memory` 子句证明 `mem` 不变，`entry` 子句证明 `Entry` 仍成立。
- 方案选择：我没有只给 `boot` 加 ensures，而是做成一条和 `Inv` 并列、由 `boot` 建立、由 `trap` 和 `reap` 保持的不变式 `Entry`。只给 `boot` 加 ensures 时，`trap` 和 `reap` 之后的保持仍要靠 TRUST.md 的文字拼接，这正是审阅指出的缺口。`Entry` 没有并进 `Inv` 的定义：`Inv` 就是 `Isolated`，`Isolation.antt` 的 `iso_*` 引理和 `proofs/Lib.antt` 里 8 处调用它们的答案都按 `Isolated` 的四元组构造或拆开它，并进去要改写这些证明，而分开写的两条不变式在每个入口的合约里同时出现，效果相同。`sstatus` 在 `Entry` 里只要求 SPP 为 0，因为跳板在每次陷入时用硬件的 `sstatus` 覆盖这个字段，硬件值的其他位不一定等于 `user_sstatus`；首次运行前的精确值由 `Initial` 给出。证明成本是代码读数增加约 4,300，其中 `Isolation.antt` 约 2,200（七条引理），`proofs/Lib.antt` 约 1,700（`load_task` 两个返回点和 `trap` 五种陷入原因的答案）。`boot` 的循环不变式、`boot` 的 `entry` 子句、`reap` 的两个新子句都由默认策略证明。
- 新增反例 5 个，都在写明的目标上失败：`load_task` 置 SPP、`load_task` 给错内核栈、`load_task` 把 `kernel_satp` 写成 0，失败在 `kernel-load_task-returns-clause-initial`；`reap` 写下一个任务的 TrapContext 页，失败在 `kernel-reap-returns-clause-memory`；装载任务时改写任务 0 的 `kernel_sp` 字段，失败在同一个 `initial` 答案上。最后这个属于 M4 第 10 节说的第二类：插入的写入让答案里引用的内存名字对不上，但合约本身对它也不成立，因为任务 0 若是活的，它的 `kernel_sp` 字段不再是内核栈顶。前三个是语义不符（`grind` 找不到证明）。
- A3 改写为四种情况分别由哪条合约保证：首次运行由 `load_task` 的 `initial` 与 `boot` 的 `entry` 子句；当前任务由 `trap` 的 `context` 与 `entry` 子句，胶水层只需保证借出的 `ctx` 在进入时就是这一页的内容；其他活任务由 `trap` 的 `entry` 子句；经过 `reap` 由它的 `memory` 与 `entry` 子句。两次调用之间跳板与用户态的写入仍由胶水层保证，A3 写明了跳板只写通用寄存器、`sstatus`（SPP 为 0）和 `sepc`。

**F2　SAFETY 注释。** 改成 "every HAL method that takes a physical address requires another frame (A4)"。

**F3　A9 的引用。** `KERNEL` 的注释和 SAFETY 注释都引用了 A1、A2、A9；A9 正文把 `PLATFORM` 也列上了。

**F4　`mem` 的范围。** `hal.rt` 的文档注释改成与 A4 相同的说法：`mem` 描述内核映像之后的帧区，合约不使用其他地址。

**F5　`scause` 的异常码。** TRUST.md 的转写清单改为"异常码 8、2、1、5、7、12、13、15"。`main.rs` 的 `decode` 本来就含 1，文件里没有另外的清单，所以只改了 TRUST.md。

**F6　其他注释。** `user_sstatus` 的注释照 `main.rs` 写全（SPP、SIE、FS、VS 清零，SPIE 置位）；"`pa` lies in a frame the allocator handed out" 改成 "`pa` lies in the frames after the kernel image, which `Platform::check` enforces"。

**结果。** 胶水层只改了 `os/src/main.rs` 的两处注释（+5 −3 行，文件 254 行，胶水登记表已更新）；TRUST.md 改了 5 行（A3、A4、A9、转写清单的 `scause` 一行、胶水登记表的 `main.rs` 一行）。全部验证通过，85 个反例全部在写明的目标上失败（本轮新增 5 个），共 671 秒；冷启动验证 9.6 秒；`scripts/rt2rs-check.sh` 通过。QEMU 检查器 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16，内核栈实测最大深度仍是 776 字节。预算：代码 105,673 / 200,000（52.8%），其他 9,189 / 20,000（45.9%）；比本轮开始时代码多 4,305，其他多 246（全部来自 5 个新反例）。本轮代理墙钟约 10 分钟写代码和文档，机器时间见上。

## 第二轮审阅修订

PR 5 合并后，对修订版（提交 `0819879`）的盲审列了 F1 到 F9，主人决定另开一个 PR 处理。本轮从 12-22 07:10 开始，07:25 提交全部代码，之后在 FEVM 上跑反例、QEMU 和冷启动验证。审阅者说明，各条"验证仍会通过"的改法是按合约推断的。我先在 main（`43d49d9`）上把审阅里的 8 个改法逐个跑了一遍：6 个确实全部通过验证（`satp`、`current_trap_frame`、`kernel_satp` 的改法，帧区只读，删去 `x[2]`，时钟中断跳过一条指令）；另 2 个（跳板映射到错的帧、`reap` 改写 `ekernel`）构建失败，但失败在手写答案里，Rattle 没有报告任何未证的合约目标，所以合约本身并不拦它们。

**F1　胶水层用到的三个内核函数。** `satp`、`current_trap_frame`、`kernel_satp` 都加了合约，写法与审阅相同；`page_table::token` 在上一轮已有合约（结果等于规格里的 `satp`）。三个合约都由默认策略证明。A3 写明胶水层借出的页、`trap_return` 切换的地址空间、打开分页用的地址空间都依赖这三条合约。反例 3 个，分别失败在三个函数的 `returns` 目标上。

**F2　跳板页与内核地址空间的映射。** 全部证出来了，没有写成前提。

- `identity` 新增 `mapped` 子句：成功时 `[start, end)` 的每一页映射到自己，权限是给定的，并且原先映射的页都保持不变（`Keeps`）。循环不变式加了这两项，步骤引理是 `idmap_step` 和 `keeps_map`：`map` 成功时那一页原先没有映射，所以别的页不变。
- `map_trampoline` 新增 `trampoline` 子句：成功时跳板页（`TRAMPOLINE / 4096`）映射到 `strampoline / 4096`，权限 R、X（5），并且原先的映射不变。
- `kernel_space` 新增 `mapped` 子句：返回的根满足 `KernelMap`，即跳板页的映射，以及 text（R、X）、只读数据（R）、数据（R、W）、BSS（R、W，内核栈在其中）和到 `MEMORY_END` 的帧区（R、W）的恒等映射。证明把六步串起来，每一段的映射由之后各段的 `Keeps` 保住。
- 不变式：`Isolated` 的第四个参数从 `ekernel` 换成整个 `Machine`，新增第五项 `KernelMap`（内核根），`Home` 新增第五项（每个活任务的根把跳板页映射到跳板的帧）。各条 `iso_*` 引理多出一两行：内核根的映射由已有的 `Same … kr` 保持，任务根的跳板页在高半区，由 `Step` 的 `High` 或其他任务的 `Same` 保持。装载器的 `fill` 和 `load` 新增 `trampoline` 子句，`fill` 里之后映射的页都在跳板页之下，用 `High` 和 `Outside` 保住它。
- 代价：`Space.antt` 约 770 个 token，`Isolation.antt` 约 450，`proofs/Lib.antt` 约 1,500，`.rt` 合约约 500。其中一处副作用是 `trap` 调用 `dispatch` 的前提不再由默认策略证明，所以恢复了 M4 删去的 `home_lent` 引理（这次它被用到了）。
- A2 按审阅改写：映射事实改为引用这些合约；`stvec` 指向 `__kernel_trap` 时内核报告后关机，`trap_return` 写 `stvec` 之后到 `sret` 之前、`trap_handler` 写 `stvec` 之前，`stvec` 指向跳板，这两段代码只访问跳板页、TrapContext 页和内核栈，它们本身不引发异常靠审阅。
- 反例 5 个：跳板映射到下一帧（`trampoline` 子句）、帧区只读、内核栈只读、text 不可执行（三个都在 `kernel_space` 的 `mapped` 答案上，`grind` 推出的权限与合约不符）、`identity` 把页映射到下一帧（循环不变式的答案）。

**F3　`sepc` 与用户寄存器。** 证出来两处，其余写进 A3。

- `dispatch` 新增 `resume` 子句（`sepc` 加 4），`trap` 新增 `resume` 子句：系统调用之后 `sepc` 加 4，其他陷入原因不改 `sepc`。两者都由默认策略证明。
- A4 中 `trap_context` 的公理扩展到整页：借用结束时偏移 `8 * j` 处是 `x[j]`，264 处是 `sepc`。`load_task` 新增 `start` 子句：新任务的 x2（栈指针）是它的栈顶（`Task.heap_bottom`，装载时等于 `stack_top`）。
- 首次运行的入口没有写进合约：`Task` 不记录入口，要表述"`sepc` 等于 ELF 入口"，得给 `Task` 加一个只为证明而存在的字段，或者让 `load_task` 的合约引用 `h.app(i)` 的内容，而后者不在 HAL 的 ghost 模型里。入口与栈指针在 `boot` 装载其他任务时保持，依据与 `Initial` 相同，也没有并进 `Initial`，因为 `Initial` 的字段都是所有任务共用的内核值，加入每个任务各自的值需要另一种不变式。A3 写明了这几点。
- 反例 3 个：删去 `x[2]`（`start` 答案）、时钟中断让 `sepc` 加 4（`trap` 的 `resume`）、系统调用不加 4（`dispatch` 的 `resume`）。

**F4　`reap` 保持 `machine`。** `isolated` 子句加了 `k.new.machine ≡ k.old.machine`。反例"`reap` 把 `ekernel` 清零"失败在这个子句的答案上。

**F5　`user_sstatus` 的注释。** 照审阅改写：SIE 清零只在 `__restore` 剩下的 S 态指令里起作用，`sret` 把 SPIE 复制进 SIE。A1 也补了这一点。

**F6　UBE。** 选了改代码：`rust_main` 计算 `user_sstatus` 时也清 UBE（第 6 位），用户态按小端访问数据不再依赖固件。`hal.rt`、胶水登记表和 A1 的描述随之更新，并写明其余位取固件的值。

**F7　`hal.rt` 的 trait 文档。** 改为"每个按物理地址访问的方法"。

**F8　`platform.rs` 的 SAFETY 注释。** `read_u64`（其余三个沿用它）改为：`check()` 把地址限制在帧区，内核的合约让它避开借出的那一帧，那是唯一被 Rust 引用覆盖的帧（A4）；`trap_context` 的注释照此修改，并说明返回的引用借用了平台，所以它存在期间没有别的 HAL 访问碰到这一页。

**F9　A3 的归类。** 改为"`mem` 之外有三种写入：`kernel::trap` 运行时经借出的 `&mut TrapContext` 写……；两次调用之间，跳板写……，用户态写……"。

**结果。** 胶水层改了两个文件：`os/src/main.rs` +12 −7 行（清 UBE 的一行代码和一个常量，其余是注释），`os/src/platform.rs` +5 −3 行（只有注释）。TRUST.md +6 −6 行（A1、A2、A3、A4 和胶水登记表的两行）。全部验证通过，97 个反例全部在写明的目标上失败（本轮新增 12 个），共 808 秒；冷启动验证 10.3 秒；`scripts/rt2rs-check.sh` 通过。QEMU 检查器 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16，内核栈实测最大深度仍是 776 字节。预算：代码 109,009 / 200,000（54.5%），其他 9,691 / 20,000（48.5%）；比本轮开始时代码多 3,336，其他多 502（全部来自 12 个新反例）。本轮代理墙钟约 15 分钟写代码和文档，机器时间见上。

## 第三轮审阅修订

PR 6 合并后，对它（提交 `c71d228`）的盲审列了 F1 到 F7，主人决定再开一个 PR 处理。本轮从 12-22 08:36 开始，08:43 提交全部代码，之后在 FEVM 上跑反例、QEMU 和冷启动验证。审阅里"验证仍会通过"的改法是推断，我先在 main（`d6e8852`）上实测：时钟中断清零 `ra`、分配器越过 `MEMORY_END`、任务从入口之后 4 字节开始，三个都通过验证；系统调用之后把 a0 清零构建失败，但只是因为插入的代码让手写证明引用的名字对不上，Rattle 没有报告任何未证的合约目标。

**F2　`trap` 的通用寄存器。** 证出来了。`trap` 新增两个子句：`registers` 说系统调用以外的陷入原因不改 `ctx.x`，由默认策略证明；`answer` 把 `dispatch` 的 `answer` 子句带出来，即系统调用之后 a0 是 `Answer` 规定的值（`yield` 为 0），其余寄存器不变，手写答案约 20 行，按五种陷入原因分支，非系统调用的四支由 `cause` 不等推出矛盾。反例 4 个：时钟中断清零 `ra`、缺页时清零栈指针（`registers`），系统调用后把 a0 或 a1 清零（`answer`，写在 `match` 之后，所以手写证明的名字不变，失败的原因是寄存器的值与 `dispatch` 留下的不同）。

**F3　固件留下的 CSR 状态。** 改了胶水代码，另把仍取固件值的部分写进 A1。胶水代码的改动有两处：`user_sstatus` 不再从进入内核时的 `sstatus` 清位得到，而是从零构造（UXL 为 2，SPIE 为 1，其余可写位为 0），所以 SUM、MXR、SPELP、SDT、UBE 都不再取固件的值；打开分页后 `sie` 改用 `csrw` 写成只开 STIE，固件即使开了 SSIE 或 SEIE 也被覆盖。`main.rs` 因此删去了读 `sstatus` 的三行和五个不再用的常量。仍取固件值的是 `senvcfg` 和 `scounteren`，它们只影响用户程序在自己的空间里能做什么，A1 写明了这一点和实测值。我没有用 `csrw` 把 `senvcfg` 清零，因为没有实现 Ssenvcfg 的 CPU 上这条指令本身会引发非法指令。

**F1　A2 的 `stvec` 窗口。** 改为三段：`trap_return` 写 `stvec` 到 `sret`；整个 `__alltraps`；`trap_handler` 的序言。访问对象加上内核 text，"位置"一栏加上 `os/src/trap.S`，并写明这些窗口里的异常会重新进入 `__alltraps` 而不是 `__kernel_trap`：内核不报告，在任务空间的窗口里还会让 TrapContext 页的 SPP 为 1，A3 的结论失效。所以三段代码不引发异常仍靠审阅。

**F4　`mstatus.SBE`。** 写进 A1：S 态的显式访问和页表遍历按小端进行，这由 `mstatus.SBE = 0` 决定，S 态读不到也改不了，靠固件设定；QEMU 只支持小端，SBE 固定为 0。"属于"一栏加上 T2。转写清单里 HAL 内存模型一行也引用了 A1。

**F5　转写清单。** 新增一行：`sstatus` 的 SIE、SPIE、UBE、SPP、VS、FS、SUM、MXR、SPELP、SDT、UXL 各位，`sie.STIE`，以及规格中的 `UserMode`。

**F6　TrapContext 帧的上界。** 证出来了：`Frames::init` 的 `pool` 子句加了 `f < end`，`Isolated` 的第二项从"在内核映像之后"加强为"在内核映像之后、帧号小于 557056（`MEMORY_END / 4096`）"。这两处都由默认策略证明，各条 `iso_*` 引理不用改。`trap_handler` 的 SAFETY 注释写上了上界和 `KernelMap` 的可写映射，并引用 `current_trap_frame` 的合约。反例"分配器越过 `MEMORY_END`"失败在 `boot` 循环不变式的初始化上。审阅提到的 ASID 依赖根表帧号小于 2^44，这一点由 `Good` 中 `Shape` 的第一项保证，不靠 `Platform::check`。

**F7　措辞。** `trap_return` 的注释改为"每个活任务的空间，而 `run` 恢复的任务是活的（`Resumable`）"；A3 改为"除 `boot`、`trap`、`reap` 外，胶水层还用到三个读取函数"；`hal.rt` 和 `main.rs` 改为"每个按物理地址或帧号访问内存的方法"。

**两件核对事项。** 第一，`trap_handler` 的序言：在 FEVM 上用 Rust 工具链带的 `llvm-objdump`（LLVM 23.1.5）反汇编本仓库构建的 `target/riscv/os`，`trap_handler` 从 `0x8020436a` 开始，依次是 `addi sp, sp, -0x20` 和三条 `sd`（`ra`、`s0`、`s1` 存到栈上），然后 `auipc`、`addi` 算出 `__kernel_trap`（`0x80202000`）并 `csrw stvec`。序言只调整 `sp` 并写栈，没有栈探测之类访问别处的指令。第二，Ssdbltrp：我在一个不提交的副本里给 `rust_main` 和 `trap_handler` 加了打印 CSR 的代码，在 FEVM 的 QEMU 10.2.1 上运行。OpenSBI v1.8 报告的 hart 扩展是 `sstc, zicntr, zihpm, zicboz, zicbom, sdtrig, svadu`，没有 Ssdbltrp；每次从 U 态陷入时读到的 `sstatus` 都是 `0x200000020`，SDT（第 24 位）为 0。所以在已测平台上，内核态的第二次异常不会变成交给 M 态的双重陷入。同一次运行测得 `entry.S` 清过之后 `sstatus = 0x200000000`、`sie = 0`、`senvcfg = 0`，已写进 A1。扩展列表里有 Svadu，A8 已经说明叶子 PTE 都置了 A、D 位，所以硬件不会写页表。

**结果。** 胶水层只改了 `os/src/main.rs`（+23 −25 行：`user_sstatus` 从零构造、`sie` 用 `csrw`，删去读 `sstatus` 的三行和五个常量，其余是注释），`platform.rs` 未改。TRUST.md +6 −5 行（A1、A2、A3、转写清单新增一行和 HAL 内存模型一行、胶水登记表 `main.rs` 一行）。全部验证通过，102 个反例全部在写明的目标上失败（本轮新增 5 个），共 866 秒；冷启动验证 10.2 秒；`scripts/rt2rs-check.sh` 通过。QEMU 检查器 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16，内核栈实测最大深度仍是 776 字节。预算：代码 109,549 / 200,000（54.8%），其他 9,969 / 20,000（49.8%）；比本轮开始时代码多 540，其他多 278（全部来自 5 个新反例）。本轮代理墙钟约 8 分钟写代码和文档，加上 FEVM 上的核对和运行。

## 第四轮审阅修订与已知缺口

对 PR 7（提交 `e8af699`）的盲审列了 F1 到 F9。主人决定在 PR 7 里修 F1 到 F5，F6 记为已知缺口，F7 到 F9 不做，实验到此结束；协调者补充，需要较长实测或证明的部分直接列为缺口。本轮从 12-22 09:12 开始，09:13 提交全部改动，之后在 FEVM 上跑验证、反例和 QEMU。

**F1　A1 多出的单元格。** 删去了旧版本留下的"位置"和"属于"两格。

**F2　内核空间窗口里的二次异常。** A2 改为：这些窗口里 `sscratch` 中是上一次陷入的那个任务的用户栈指针（第一次进入用户态之前是固件留下的值），`csrrw` 把它换进 `sp`，随后的存储落在用户选定的地址上；内核空间把数据、BSS 和帧区都按原地址可写地映射，所以内核内存可能被用户寄存器改写，随后读出的 `satp`、栈指针和跳转地址不再可信。A2 也写明了这使"三段代码不引发异常"成为一条重要的审阅前提。

**F3　Sv39。** 登记为新公理 A10 的第一项，并加了运行时检查：`rust_main` 写 `satp` 之后用 `csrr` 读回，与写入值不等就经 `assert!` 报告后关机。这是本轮唯一的胶水代码改动，`os/src/main.rs` +5 −1 行（一个 `let`、一条 `csrr`、一条 `assert!` 和两行注释），文件 261 行，胶水登记表已更新。跳板写给用户空间的 `satp` 用同一个模式，所以这一次检查也覆盖它们。

**F4　M 态固件状态。** 新增 A10，内容取自 OpenSBI v1.8 在已测平台上的启动信息：`MEDELEG = 0xf4b509`、`MIDELEG = 0x1666`（U 态 `ecall`、三种缺页和 S 态时钟中断都委托给 S 态；非法指令和访问错误由 OpenSBI 处理后转给 S 态，实测非法指令测例照常得到 `scause = 2`）；PMP 的 Domain0 区域只对 S/U 关闭 OpenSBI 自身的 `0x80000000` 到 `0x8005ffff`；hart 有 2 个调试触发器。`menvcfg`、触发器是否被布置、`mstatus.SBE` 的值拿不到实测值，A10 写为"未实测"，并列入下面的缺口。A1 中"仍取固件值的 CSR 有两个"改为"影响用户态的 S 态 CSR 中仍取固件值的有两个"，原先"QEMU 实现为只支持小端"一句改为未实测的推断。

**F5　A3 的过时措辞。** 改为"`rust_main` 从零构造它，SPP 为 0"。

**F6　首次运行的 `sepc` 与通用寄存器。** 不改代码，记为已知缺口（见下表第 1 条）。审阅给出的第一个反例（`sepc: image.entry + 4`）我在第三轮已经实测：它在 main 上通过验证。

**结果。** 胶水层只改了 `os/src/main.rs`（+5 −1）；TRUST.md +5 −4 行（A1、A2、A3、新增 A10、胶水登记表 `main.rs` 一行）。内核 crate 没有改动。全部验证通过，102 个反例全部在写明的目标上失败（本轮没有新增，内核 crate 没有改动），共 856 秒；`scripts/rt2rs-check.sh` 通过。QEMU 检查器 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16，`satp` 读回检查通过，内核栈实测最大深度仍是 776 字节。预算：代码 109,587 / 200,000（54.8%），其他 9,969 / 20,000（49.8%）；内核 crate 没变，代码读数比上一轮多的 38 个 token 来自 `main.rs`。本轮代理墙钟约 5 分钟写改动和文档，加上 FEVM 上的运行。

### 已知缺口

下面每条写缺什么、为什么没做，以及它影响隔离还是只影响功能。"影响隔离"指缺口成立时，任务之间、或任务与内核之间的隔离可能被破坏；"只影响功能"指用户程序可能得到错误结果，但碰不到别的任务或内核。

| 序号 | 缺口 | 为什么没做 | 影响 |
| --- | --- | --- | --- |
| 1 | 已在 ch5 补上：首次运行的 `sepc` 是 ELF 入口、x2 是栈顶、其余寄存器为 0（`specs.isolation.Starts`，经 `Runs` 出现在 `boot`、`load_task`、`replace_task` 的合约里），后一次装载不改别的活任务的任何一帧（`load_task` 的 `others`） | 序号保留，因为别处按序号引用 | 无 |
| 2 | `stvec` 指向跳板时的全部 S 态指令已在 CPU 模型上证明不引发异常（见 `docs/trampoline-report.md`），也已在 Sail 的 RISC-V 模型上证明（`docs/sail-report.md`）。剩下的缺口是定理的前提：Sail 的模型与真实 hart 一致（A11），它的译本没有走样（A14），映像里的指令就是表（A12，CI 反汇编核对），胶水层进入 `__restore` 时的状态（A3），SIE 为 0（A1），固件留下的 TVM、TSR 和 `hstatus`（A10） | 模型是规范的转写，胶水层和映像不在 Rattle crate 里 | 影响隔离：前提不成立而窗口里发生异常时，内核内存可能被用户寄存器改写 |
| 3 | 跳板以外的汇编与胶水层（`entry.S`、`linker.ld`、`main.rs`、`platform.rs`、`sbi.rs`）和跳板汇编的生成器的正确性靠审阅（T4）；生成的跳板另由反汇编核对 | 胶水层是手写 Rust 和汇编，不在 Rattle crate 里 | 影响隔离 |
| 4 | 硬件只在叶子的 A 或 D 为 0 时写 PTE，从不写指针 PTE（A8）。页表里每个有效项的编码已经证明：叶子的 A、D 为 1，指针的 U、A、D 为 0，保留位为 0（`Shape` 中的 `PointerCode` 与 `LeafCode`） | 这是硬件的行为，属于 T1；已实测平台报告 Svadu | 影响隔离：硬件改写页表会让 `mem` 模型与真实内存不一致 |
| 5 | `menvcfg` 中影响 S 态的位（LPE、SSE、PMM 等）没有实测值（A10） | S 态读不到，OpenSBI 的启动信息不报告 | 可能影响隔离（例如 S 态的指针掩码会改变内核访问的地址）；已测平台报告的扩展里没有 Zicfilp、Zicfiss 和指针掩码，所以这些位在那里不起作用 |
| 6 | 固件是否布置了调试触发器没有实测值（A10） | S 态读不到 `tdata` 的 M 态配置，OpenSBI 不报告 | 影响隔离：CPU 模型没有触发器，触发器若在跳板窗口里命中，就是缺口 2 所说的异常 |
| 7 | `mstatus.SBE = 0`（S 态按小端访问内存和遍历页表）没有实测值，"QEMU 只实现小端"是没有查源码的推断（A1、A10） | S 态读不到 `mstatus`，查 QEMU 源码不在本轮范围 | 影响隔离：字节序不对时 `mem` 模型和 MMU 读到的 PTE 都与证明不一致 |
| 8 | 委托和 PMP 的依据只是 OpenSBI v1.8 在 QEMU 10.2.1 上的启动信息，没有覆盖别的固件或 CPU（A10）；没有 Ssdbltrp 也只在这个平台上核对过（A1） | 只有这一个平台 | 委托或 PMP 不对时表现为陷入走错或访问错误，多半是安全失败；Ssdbltrp 只影响内核能否报告第二次异常 |
| 9 | `senvcfg`、`scounteren` 和 `hstatus` 取固件的值（A1、A10；实测 `senvcfg = 0`，`hstatus` 只有 OpenSBI v1.8 的源码依据）；`mstatus` 的 TVM、TSR 同样只有源码依据 | 没有相应扩展的 CPU 上写 `senvcfg` 或 `hstatus` 会引发非法指令；`mstatus` 在 S 态读不到 | `senvcfg.CBIE` 为 `0b11`、`hstatus` 的 SPV 或 HU 为 1、TSR 为 1 时影响隔离；`scounteren` 只影响功能 |
| 10 | 只有启动 hart 进入内核（A9），靠 OpenSBI 的 `fw_dynamic` 和 QEMU 的默认 hart 数 | 是平台配置，不是内核代码 | 影响隔离：第二个 hart 进入内核时 `KERNEL` 不再独占 |
| 11 | 内核栈深度是实测值（M4 为 776 字节，上界 64 KiB），不是静态分析的上界，栈下面也没有保护页 | 没有做调用图的静态分析 | 影响隔离：栈溢出会改写 BSS 中的内核状态 |
| 12 | rt2rs 擦除、rustc 和链接的正确性（T3），社区构建的工具链与 Rattle、AnTT 本身的可靠性（T6） | 属于可信条目，不在实验范围 | 影响隔离 |
| 13 | 规格本身是不是想要的：系统调用语义、ELF 字段、Sv39 与 `sstatus` 的位定义、CPU 模型都按规范或参考实现转写，靠审阅（T5） | 转写这一步无法由工具检查 | 两者都可能 |
| 14 | 内核自己的消息，合约只说哪几处可以输出，每处至多 128 字节（`Logs`）。写什么没有规定，也没有规定必须写：该报告时一个字节都不输出，或者把一条短消息输出两遍，都满足合约。`write` 打印的内容由 `Prints` 说明，`read` 怎样等待和取走输入由 `Takes`、`Reading` 说明，见 `docs/io-report.md`。`clock` 的语义（单调、与真实时间一致）不在合约里。定时器的合约（HAL 的 `dev`）说明时钟中断把截止时刻设在当时的 `clock` 加一个时间片，此外没有别的陷入和 `reap` 改它；中断到时是否真的来，合约没有说。`boot` 的 `dev` 子句对定时器几乎对任何值都成立，它不保证启动时设好了定时器，这一点靠读代码 | 消息的格式要给 `fmt` 和 `log` 写内容合约，这次不做；时钟经硬件实现；合约没有办法指出 `boot` 中途的状态 | 只影响功能 |
| 15 | 活性与公平性：没有证明所有任务最终结束，也没有证明各任务得到的运行次数与优先级成正比；合约给出每次选择的规则（`Turn`）和 pass 差距的上界（`Paced`），由它们推出公平性还需要跨多次陷入的论证 | 合约只描述每一步；公平性证明不在 ch5 的范围内 | 只影响功能 |
| 16 | 审阅 F7 到 F9（`trap_handler` 注释里当前任务为何是活的、A1 中 OpenSBI 版本写法不一致、转写清单缺 `stvec` 格式等） | 主人决定不做；其中 `sstatus` 的 WPRI 位已补上：`UserMode` 现在规定每一位 | 只是文档和注释 |
| 17 | 跳板的定理停在跳到 `__trap_entry` 的那条指令：没有说在内核地址空间里取下一条指令会成功，也没有说内核栈已映射（见 A3）；没有把“TrapContext 帧和用户可写的帧都不是跳板所在的帧”写成结论；`Saves` 只约束末态的内存，不排除表在中途改写页表再改回 | 盲审列为可选的加强，这次不做；映射本身由 `KernelMap` 证明，真实的表没有中途的改写 | 影响隔离，现状由 `KernelMap`、`Inv` 和读表保证 |
| 18 | 跳板定理的前提能同时成立，没有完整的机器检查过的例子（A11）。`Rounds.antt` 证明了一部分：`Kernel::EMPTY` 的各部分满足 `boot` 的前提（`boot_ready`）；从任何可以运行任务的状态出发，hart 和胶水层的各项假设能与 `trap`、`reap` 的前提同时成立，而且对两份合约允许的每个结果，都凑得成完整的一步（`turn_exists`、`step_open`）。`sail/whole` 证明了关于 Sail 的部分：任给满足 `Current` 的内核内存，都有满足三条 Sail 定理全部前提的状态。没有证明的有两件：存在一个可以运行任务的状态；`trap` 和 `reap` 的合约在前提成立时总有结果。合约只有部分正确性（第 20 条），代码通过了证明，说明的只是返回时满足合约 | 要证明三个入口都终止且不 panic，或者手工构造一个满足 `Inv` 的完整内核状态，再给出 `trap` 和 `reap` 在它上面的结果，成本高 | 若前提矛盾，定理就没有内容；内核在 QEMU 上实际运行，这是旁证，不是证明 |
| 19 | 类型是 `PT_LOAD` 而字段不合格的程序头（文件范围越出文件，或 `filesz` 大于 `memsz`）被跳过，`exec`、`spawn` 仍然成功，程序缺少那一段（`Image` 的注释） | 保持现有行为，只如实写明 | 只影响功能：缺的是这个进程自己的页，访问时缺页被杀 |
| 20 | 没有标 `#[total]` 的函数只有部分正确性：合约说的是返回之后的情况，不排除不返回或 panic。Rust 方言的模块在溢出和越界时 panic，分配器的 `free` 也有两条断言。读代码没有找到用户能触发的 panic：地址和长度先与 2^38 比较，`sbrk` 和 ELF 字段用 checked 运算，表满、PID 用完和帧不够都返回 −1 | 要逐个证明终止和无 panic，工作量没有估计 | 影响可用性：panic 会报告后关机；不影响隔离 |
| 21 | 内核页表多出的映射没有合约：`KernelMap` 说明该有的映射都在，没有说没有别的映射。`boot` 多映射的页会占用页表帧，`NoLeak` 把它们算作内核的 | 只影响能用的帧数，内核页表只在 `boot` 里建一次 | 只影响功能：空闲帧变少 |
| 23 | “帧不够”这条失败原因（`Short`）按每页三帧计算，请求很大时过宽：连续的页共用页表，超过 10,752 页（42 MiB）的 `mmap` 或 `sbrk` 在任何状态下都满足它，而空闲帧其实够用；`fork` 的父进程超过约 8,000 页时同样如此 | 更紧的界要让 `page_table::map` 的合约按缺哪几级页表分别说明取了几帧，估计 1,500 到 2,000 个代码 token；现有测例没有这么大的请求 | 只影响功能：一个对大请求总返回 −1 的实现会被合约接受，代码本身不会这样 |
| 24 | 合约允许而不公平的行为，之一是优先级：它没有上限，设到 2^62 以上时步长只有 1，审阅者的模拟里这个进程在 4 万次切换中全部被选中，别的进程要等它运行约 2^58 片。高优先级的父进程反复 `waitpid` 并让出，会在很长时间里一直选中自己，等不到子进程运行。换成 stride 之后，“让出时只要别人就绪就一定换人”和“每个就绪任务至多等 63 次切换”都不再成立；合约没有给出等待的上界，实际的等待取决于其他进程选的优先级。步长至少为 1，所以进程固定时仍有上界，约 63 × 2^61 次切换，大到没有实际意义。之二是 `fork`、`spawn`：新进程从最小的 pass 起，进程越多得到的时间越多；同一模拟里，优先级都是 16、另有 3 个普通进程时，`fork` 出 60 个进程一起空转占 95% | 代码就是这样，合约如实描述，注释写明了。参考内核的 ch5 分支没有实现 stride：就绪队列是先进先出，`set_priority` 返回 −1，留给学生完成，所以没有可以对照的行为 | 只影响功能：别的进程变慢，隔离不受影响；每个进程最终会再次被选中这一点没有证明（第 15 条） |
| 25 | 让出或退出时不重设定时器，下一个任务只得到这个时间片剩余的部分，却按整个步长计费。程序可以用 `get_time` 看准时刻，在时钟中断之前一点点让出，占到几乎全部时间：审阅者的模拟里，优先级都是 16，只有 1 个普通进程时，它占 99.0%，另一个只有 0.96%；有 3 个普通进程时，它占 33.0%，紧跟在它后面的那个只有 0.32% | 合约规定时钟中断以外的陷入不动定时器，这样没有进程能推迟下一次中断；按实际用时计费需要另外的设计，这次不改行为。参考内核 ch5 分支同样只在时钟中断时重设 | 只影响功能；数字来自模拟，没有在 QEMU 上实测 |
| 26 | `read`、`get_time`、`waitpid` 的合约没有说分配器不变。哪些帧被占用由 `Inv` 和 `NoLeak` 定下，剩下没有规定的是下次从哪里开始找空闲帧（推断） | 补一句不长，但反例表守不住：表里每条反例只改一个文件，而只改一个文件的错误版本写不出来，因为 `Frames` 的字段是私有的，而取一帧会把它清零。改两个文件的错误版本写得出来，而且能通过证明：独立审阅时给 `Frames` 加一个把 `hint` 清零的方法，再让 `get_time` 调用它，改一处手写证明后整个内核通过。`read` 和 `waitpid` 没有实测，按同一道理推断 | 只影响以后分到哪一帧 |
| 27 | `sail/mutants.tsv` 没有改动 `sail/whole` 自己的陈述或前提的反例。试过一条：把 `Board` 里“陷入入口是 4 的倍数”放宽成 2 的倍数，构建在 `sail_saves` 上失败。Sail 上的定理也没有覆盖时钟在跳板中途前进、M 态中断、`ecall` 的整步，以及两次穿过跳板之间 TLB 不变式的保持（`docs/sail-report.md`） | 反例表属于“其他”读数，加上这一条会超过停止线；其余几项要在 Lean 里补证明 | 不影响内核的证明；影响的是 Sail 上的定理覆盖多少。放宽 `sail/whole` 的前提会让它自己的证明失败，构建能发现；加强前提使定理变弱，没有反例守着 |

## 陷入原因与任务去向

**缺口。** 前面几轮的合约没有说陷入原因决定任务的去向。`dispatch` 的 `answer` 子句说了 93 得到 `Exit`、124 得到 `Yield`、其余得到 `Resume`，`sched::switch` 的 `Effect` 说了每种 outcome 的效果，但 `trap` 没有导出这两者，只保证结果是合法的调度状态（`Handled`）。

**怎么发现。** 有人读 `kernel.rt` 时推断出这一点，之后在 main（`3036bd1`）的副本上实测：缺页返回 `Resume`、时钟中断返回 `Resume`、`exit` 之后改成 `Resume`，三个改动都通过 `bazel build //kernel`。QEMU 检查器只发现第一个；第二个因为测例会主动让出或退出，第三个因为检查器不看用户库反复打印的 `sys_exit never returns!`，都没有被发现。本轮又实测了第四个改动：让出时即使有别的就绪任务也仍选当前任务，它在 `3036bd1` 上同样通过验证。这个缺口影响功能和可用性，不影响隔离，因为 `Inv`、`Entry` 和 `others` 对任何 outcome 都成立。

**怎么补上。**

- `trap` 新增 `fate` 子句：时钟中断对应 `Effect … Yield`；时钟中断和系统调用以外的原因（缺页、非法指令、其他）对应 `Effect … Exit`；系统调用按 a7，93 对应 `Exit`，124 对应 `Yield`，其余对应 `Resume`。
- 新增规格 `FirstReady st from n`：n 是 `from` 之后按轮转顺序的第一个就绪任务，与 `from` 相距 d 步（1 到 32），中间经过的任务都不就绪；走满 32 步才回到 `from` 自己。
- `Effect` 的 `Yield` 新增一项 `FirstReady old.status old.current new.current`。它包含了"有别的就绪任务时，下一个不是当前任务"：回到当前任务要走满 32 步，这时其他任务都不就绪。没有这一项时，时钟中断返回 `Resume` 仍会通过，因为原来的 `Yield` 只要求任务没有退出且没有待回收的内存。
- `Effect` 的 `Exit` 新增同样的一项，前提是陷入时至少有一个就绪任务。没有就绪任务时内核关机（`Picked` 的 `Shutdown`），`current` 不变。不带这个前提的写法多说了关机时 `current` 的值，默认策略证不出；带前提的写法不需要手写证明。
- `sched::pick` 新增 `first` 子句：返回 `Some n` 时 `FirstReady status from n`。`pick` 和 `switch` 的新目标都由默认策略证明，`trap` 的 `fate` 有一个手写答案。
- 新增反例 6 个。前四个是上面实测的改动，其中前三个在 `kernel-trap-returns-clause-fate` 上失败，第四个在 `sched-switch-returns` 上失败。后两个针对轮转顺序：让出时跳过第一个就绪任务、选后面的另一个就绪任务；退出后从晚一个的位置开始扫描。它们选中的都是就绪任务，也不是当前任务，在只有"不能是当前任务"这一项的版本（`bebe4d9`）上都通过验证，现在都在 `sched-switch-returns` 上失败。`exit` 的反例在 `match` 之前读 a7，并在系统调用分支里改写 outcome；构建报告的反例值是 `id = 93`、`dispatch` 的结果为 `Exit`、outcome 为 `Resume`，所以失败的原因是合约不成立。

**"轮转选择"的说法。** 本报告的全实验总结和 M1 回报都写过合约覆盖"轮转选择"，当时这不准确：`pick` 的合约只说选中的任务是就绪的，以及返回 `None` 时没有就绪任务，轮转顺序只在代码里。现在让出和退出后的选择顺序都在合约里，总结已按合约实际保证的内容改写；M1 回报作为历史记录保留原文。`TRUST.md` 和 `README.md` 没有这种说法。合约说的是每次选择的顺序，公平性和活性仍是已知缺口第 15 条。

**结果。** 没有改动胶水层、HAL 合约、内核的运行行为和 `TRUST.md`。以下读数取自并入页表项编码的改动（PR 9）之后的代码。全部验证通过，冷启动 31 秒；反例共 115 个（原有 102 个，PR 9 的 7 个，本节的 6 个），全部在写明的目标上失败，每个恰好一次，共 1,687 秒；`scripts/rt2rs-check.sh` 通过；QEMU 检查器 ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16，内核栈实测最大深度仍是 776 字节。预算：代码 112,311 / 200,000（56.2%），其他 11,454 / 20,000（57.3%）；相对 main（`27728eb`）多代码 853、其他 450（全部来自 6 个新反例）。第一部分（陷入原因与去向）用时 12-22 10:24 到 11:06，第二部分（轮转顺序，以及并入 PR 8 和 PR 9）从 11:08 到 11:54，其中全部反例约 28 分钟。

## 全实验总结

### 实测耗时

| 里程碑 | 代理墙钟（开始到最后一次代码提交） | 主要内容 |
| --- | --- | --- |
| M0 | 约 74 分钟 | 三个探针、rt2rs 最小版、工具链 |
| M1 | 约 41 分钟 | 整个 ch4 内核改写成 Rattle，内存安全，QEMU 通过 |
| M2 | 约 41 分钟 | HAL 的物理内存模型，页表的功能正确性 |
| M3 | 约 105 分钟 | 地址空间、全局隔离不变式、A6 变成合约 |
| M4 | 约 73 分钟 | 系统调用返回值、用户内存内容、ELF 装载、胶水审阅、审计清理、不泄漏帧、反例目标 |
| 合计 | 约 5 小时 34 分钟 | |

这些数字不含写报告、等待 CI 和独立审阅的时间。机器时间一直很少：单次增量验证几秒到几十秒，全表反例从 M1 的 56 秒增长到 M4 的约 10 分钟。M0 时我估计 M1 到 M4 要 8.5 到 13.5 天，M1 时估计 M2 到 M4 要 7 到 14 小时，实际 M1 到 M4 约 4 小时 20 分钟。

### 最终的可信边界

结论是：在 `TRUST.md` 的前提成立时，部署的 Rust 内核满足 `.rt` 里的合约，并且没有未定义行为。前提包括六条可信条目（T1 RISC-V 指令集，T2 SBI，T3 rt2rs 与 rustc，T4 经审阅的汇编与胶水层，T5 规范的转写，T6 社区构建的工具链与 Rattle、AnTT 本身），以及具体的公理 A1 到 A5、A7 到 A9（A6 在 M3 已由合约证明）。胶水层手写的部分是 `os/src` 下 6 个文件约 600 行，加上 `build-kernel.sh` 里生成 `link_app.S` 的 12 行。

### 证明覆盖了什么

- **内存安全与无未定义行为**：整个内核 crate；普通 Rattle 的模块（`fmt`、`sched`、`frame`、`page_table`、`space`）连溢出和越界也证明不会发生，Rust 方言的模块在溢出和越界时 panic。
- **调度**：下一个任务是某个就绪任务，没有就绪任务时才关机；陷入原因和系统调用号决定当前任务是继续、让出还是退出；让出或退出后，下一个是当前任务之后按轮转顺序的第一个就绪任务，让出的任务自己排在最后；退出的任务不再运行，退出任务的内存在陷入返回后释放。启动时第一个运行的任务，合约只说它是就绪的。
- **帧分配器与页表**：分配器只交出空闲帧并清零；`map`、`unmap`、`translate` 的功能合约，空中间表立即回收，每个有效的页表项都是规范允许的编码（上两级是指针，第 0 级是叶子，保留位为 0，叶子的 A、D 为 1），页表与分配器同步变化，每次写入只落在本树的表或空闲帧上。
- **地址空间与隔离**：每个活任务的页表是一个空间，任务之间、任务与内核之间不共享帧，空闲帧不属于任何空间，每次陷入都不触及其他任务的翻译和帧，地址空间上的操作不泄漏帧，高半区没有用户可访问的页。
- **借出的 TrapContext 页**：`kernel::trap` 运行期间，没有任何经 HAL 的读写落在这一页上；`trap` 不改变这一页里跳板依赖的四个字段。
- **系统调用**：每个调用写回 a0 的值；mmap、munmap、sbrk 映射或撤销了哪些页、权限是什么，失败时什么都不变；用户缓冲区逐页翻译并检查 U 和 R 或 W；`write_user` 写入的就是给定的字节且不改别的字节；`get_time` 写入的是调用时时钟的 `TimeVal`。
- **ELF 与装载**：文件头和程序头按小端字段解析；每个可装载段的文件字节都到了对应的用户地址，段内其余字节为零，入口等于文件头里的入口。

### 还没有覆盖什么

- **胶水层与汇编**：陷入入口、上下文保存与恢复、`satp` 切换都靠 T4 的审阅。
- **硬件不写页表（A8）**：证明保证每个叶子的 A 和 D 位为 1，硬件此时不写 PTE 仍是前提。
- **内核消息的内容**：合约不说；`write` 打印的内容后来有了合约（`docs/io-report.md`），SBI 的 DBCN 在 T2 里。
- **时间的语义**：`clock` 是 HAL 给的值，合约不说它单调或与真实时间一致；时钟中断的间隔也不在合约里。
- **用户程序的行为**：用户态写内存只靠 MMU 和不变式隔离；用户程序本身是否正确不在范围内。
- **规格本身是否就是想要的**：系统调用的语义（mmap 的 prot 位、sbrk 的下界、trace 的请求号）按参考实现转写，靠 T5 的审阅。
- **活性**：合约说明每一步做对了什么，但没有证明所有任务最终都会结束，也没有证明调度是公平的。
- **资源上界**：内核栈深度是实测值，不是静态分析得出的上界。

# TRUST.md：可信边界

本实验的结论是"在下列前提成立时，部署的 Rust 内核满足 `.rt` 里的合约，并且没有未定义行为"。下列前提由主人确认，本身不经证明。仓库里每条公理（垫片保证的前提、AnTT 中的 `axiom`、HAL 合约）都注明它属于哪一条。公理的编号不复用，所以编号有空缺：A6 在 M3 已由 `kernel::trap` 的合约证明，不再是前提。

## 可信条目（主人 2026-12-21 确认）

T1. RISC-V 指令集符合规范，不考虑硬件缺陷。

T2. SBI 实现符合 SBI 规范，不考虑固件缺陷。

T3. rt2rs 脱注解正确，`.rt` 在 x86 上的证明代表生成的 `.rs` 在 RISC-V 上正确，这包括 rustc 和链接。`.rt` 文件写 `#![targets("x86_64-linux")]`，按 64 位 `usize` 证明；riscv64 的 `usize` 也是 64 位。Rattle 的 Rust 方言在溢出和越界时 panic，生成的代码因此用 `-C overflow-checks=on -C panic=abort` 编译，越界检查是 Rust 本来就有的，panic 由胶水层报告后用 SRST 关机。rt2rs 的往返检查（`scripts/rt2rs-check.sh`）核对生成的 `.rs` 的词法单元等于 `.rt` 去掉注解后的词法单元；crate 根另外多出 rt2rs 写入的 `#![no_std]`，检查时按这一个固定头部核对。往返检查降低但不消除这一条的风险。

T4. 经审阅和修改过的汇编与胶水层正确，可以公理化。审阅由一个不看设计结论的独立审阅者逐行进行，结果附在 PR 里。启动栈和内核栈的深度上界也算在这一条里，数字由胶水层给出，见下面的胶水登记表。

T5. 把规范转写成 AnTT 定义、常量和 HAL 合约这一步不在 T1、T2 之内，靠审阅保证。下面的转写清单列出每一处转写及其出处。

T6. 社区构建的 `rattle`、`antt`、`antt-core`（`suryarajendhran/rattle-builds` 的 `rattle-3237c1496`，按 `scripts/fetch-toolchain.sh` 里固定的 SHA-256 校验），预验证标准库 `checked.tar.gz`（Bazel 以 `--define checked=take` 直接采信），以及 Rattle 与 AnTT 本身的可靠性。上游的威胁模型和已知漏洞见上游 `rattle/docs/THREAT_MODEL.md`。

## 胶水登记表（T4）

| 文件 | 行数 | 做什么 |
| --- | --- | --- |
| `os/src/entry.S` | 32 | `_start`：先关 S 态中断（清 `sstatus.SIE`）、关浮点和向量单元（`FS`、`VS` 置 Off）、把 `stvec` 指向 `__kernel_trap`，再把 `sp` 设为 `boot_stack_top` 后调用 `rust_main`；定义 64 KiB、按页对齐的内核栈；`__kernel_trap`：内核态陷入入口，4 字节对齐，跳到 `trap_from_kernel` |
| `os/src/trap.S` | 67 | 跳板 `__alltraps`、`__restore`：保存和恢复用户寄存器到 TrapContext 页，切换 `satp`，`sret`；`__trampoline_end` 标出跳板结尾，供 `rust_main` 断言跳板不超过一页 |
| `os/src/linker.ld` | 64 | 内核映像布局：加载到 `0x80200000`，跳板独占一页，内核栈在 BSS 开头；不装载的段逐个列出，构建用 `--orphan-handling=error` 链接，未列出的段让构建失败 |
| `os/src/main.rs` | 259 | 唯一的 `Kernel` 全局对象与 `Platform`；`rust_main` 清 BSS、探测 SBI 扩展、断言跳板的位置和长度、算出进入用户态用的 `sstatus`（清 SPP、SIE、UBE、FS、VS，置 SPIE，其余位取固件的值）、调用 `kernel::boot`、打开分页；`trap_handler` 读 `scause` 和 `stval`、借出当前任务的 TrapContext 页、依次调用 `kernel::trap` 和 `kernel::reap`；`trap_return` 在一个 `asm!` 块里设 `stvec` 并跳到 `__restore`；panic 和内核态陷入经 DBCN 打印完整消息后关机 |
| `os/src/platform.rs` | 114 | `hal::Hal` 的实现：经裸指针读写物理内存（每次访问检查落在内核映像之后的帧区内），DBCN 写控制台，读 `time`，TIME 设定时器，读 `link_app.S` 放进映像的应用 |
| `os/src/sbi.rs` | 65 | SBI 调用：BASE 探测扩展、DBCN 写控制台、TIME 设定时器、SRST 关机；不用 legacy 扩展 |
| `scripts/build-kernel.sh` 中生成 `link_app.S` 的部分 | 12 | 按名字排序把用户测例 `.incbin` 进映像，写出 `_num_app` 表（数量，再是每个应用的起点和终点）；没有应用时构建失败 |

栈的上界：启动栈和内核栈是同一块，64 KiB（`entry.S` 的 `.space 4096 * 16`）。`rust_main` 在它上面运行，之后每次陷入都从栈顶重新开始（run-to-completion，单内核栈）。内核和胶水层都没有递归函数。胶水层在启动时把栈涂上固定花纹，关机时报告用过的最大深度；在 ch4 全部测例的运行中，M1 的内核实测最大深度是 616 字节（FEVM 上按审阅意见修改前后各一次，以及 CI 上一次），M2 的内核是 624 字节，M3 的内核是 640 字节，M4 的内核是 776 字节，都不到上界的 2%。这个数字是实测值，不是静态分析得出的上界。OpenSBI 使用自己的栈，不占内核栈。

## 转写清单（T5）

| 转写的内容 | 位置 | 出处 |
| --- | --- | --- |
| `hex_char`、`hex_digit` | `kernel/specs/Lib.antt` | ASCII 码表；小写十六进制，高位在前 |
| 系统调用号 64、93、124、169、214、215、222、410 | `kernel/src/syscall.rt` | rCore-Tutorial 用户库 `user/src/syscall.rs`（与 Linux RISC-V 编号一致，410 为课程自定义） |
| 系统调用的语义（mmap 的 prot 位、对齐与已映射检查，munmap 的对齐检查，trace 的三种请求，sbrk 的下界） | `kernel/src/space.rt`、`kernel/src/syscall.rt` | 参考实现 ch4 分支与课程测例 `ch4_*`、`ch4b_sbrk`、`ch3_trace` |
| `scause` 的译码：中断码 5，异常码 8、2、1、5、7、12、13、15 | `os/src/main.rs` 的 `decode` | RISC-V 特权规范的 `scause` 表 |
| `TrapContext` 布局 | `kernel/src/trap.rt` 与 `os/src/trap.S` | 两处必须一致：x0 到 x31，再是 sstatus、sepc、kernel_satp、kernel_sp、trap_handler |
| Sv39 的 PTE 位（V、R、W、X、U、A、D，PPN 在第 10 到 53 位）、三级下标、`satp` 的模式值 8 | `kernel/specs/Paging.antt` 的 `valid`、`leaf`、`ppn`、`perm`、`leaf_pte`、`pointer`、`index`；`kernel/src/page_table.rt` | RISC-V 特权规范 Sv39 一节与 `satp` 一节 |
| Sv39 翻译 `translate`：从根表经两级指针走到第 0 级，有效叶子给出 PPN 和权限 R、W、X、U（`perm` 的第 0 到 3 位） | `kernel/specs/Paging.antt` | 特权规范的地址翻译过程。与硬件的差别：第 2、1 级遇到叶子（大页）时本模型给出无翻译，硬件会按大页翻译；好树的不变式 `Shape` 规定没有大页，`map` 也从不写大页。翻译结果不含 G、A、D 位，也不检查 R = 0 且 W = 1 这种保留编码 |
| HAL 的物理内存模型：每个 8 字节对齐的物理地址上一个 u64，字节按小端排列（`store`、`clear`、`byte`、`store_byte`） | `kernel/specs/Paging.antt`、`kernel/src/hal.rt` | RISC-V 非特权规范的内存模型（小端） |
| ELF64 文件头与程序头的字段偏移（魔数 0、类 4、字节序 5、机器 18、入口 24、程序头表 32、程序头大小 54、程序头数 56；程序头内的类型 0、标志 4、文件偏移 8、虚拟地址 16、文件大小 32、内存大小 40）、文件头 64 字节、`PT_LOAD`、`EM_RISCV = 243`、`PF_R/W/X` | `kernel/specs/Elf.antt`、`kernel/src/elf.rt` | System V ABI 的 ELF-64 Object File Format |
| SBI 的扩展号与函数号：BASE `0x10`/3，TIME `0x54494D45`/0，SRST `0x53525354`/0，DBCN `0x4442434E`/0 | `os/src/sbi.rs` | SBI 规范 2.0 |
| 地址空间的分区：用户内存是页号模 2^27 小于 2^26 的页（Sv39 的低半区，虚拟地址 0 到 2^38），TrapContext 页的页号是 `TRAP_CONTEXT_BASE / 4096 = 2^52 − 2`，它的权限是 R、W（`perm` 值 3），U 位是 `perm` 的第 3 位（值 8） | `kernel/specs/Space.antt`、`kernel/specs/Isolation.antt`、`kernel/src/loader.rt`、`kernel/src/space.rt` | 特权规范 Sv39 一节：合规地址（第 63 到 39 位等于第 38 位）的翻译只取决于页号的低 27 位，其余地址引起缺页；模型对所有页号都取低 27 位，比硬件多给出翻译，所以硬件完成的每次访问，翻译都等于模型在同一页号上的翻译；`TRAP_CONTEXT_BASE` 取自 `kernel/src/config.rt`，与参考实现相同 |
| 系统调用写回 a0 的值：失败为 −1（2^64 − 1），`write` 返回长度，`get_time` 和 `mmap`、`munmap` 成功返回 0，`sbrk` 返回旧断点，`sbrk` 的参数是 a0 低 32 位里的 i32，`trace` 的读请求返回字节、计数请求返回包括这一次在内的调用次数；`TimeVal` 是两个小端 u64（秒、微秒），微秒数是 `time` 除以 10（10 MHz） | `kernel/specs/Syscall.antt`、`kernel/specs/Space.antt` 的 `TimeVal` | 参考实现 ch4 分支的 `syscall` 模块与用户库的 `TimeVal` 定义 |
| QEMU virt 的常量：内存从 `0x80000000` 起 128 MiB（`MEMORY_END = 0x88000000`，对应 `-m 128M`），`time` 频率 10 MHz，内核加载地址 `0x80200000` | `kernel/src/config.rt`、`os/src/linker.ld` | QEMU virt 机器的设备树（`timebase-frequency`）与 OpenSBI `fw_dynamic` 的下一阶段地址 |

## 公理与垫片前提

| 编号 | 内容 | 位置 | 属于 |
| --- | --- | --- | --- |
| A1 | 内核态关中断：`entry.S` 在第一条指令就清 `sstatus.SIE`，不依赖固件留下的值（实测 OpenSBI 1.8.1 进入内核时 `sstatus = 0x8000000200006000`，SIE 已是 0）；此后每次陷入硬件都把 SIE 清零，进入用户态用的 `sstatus` 也清了 SIE（只在 `__restore` 剩下的几条 S 态指令里起作用，`sret` 把 SPIE 复制进 SIE），胶水层从不置位它；这个 `sstatus` 还清了 UBE，用户态按小端访问数据，其余位取固件的值；`sie.STIE` 只让用户态被时钟打断，因为高特权级的中断在低特权级运行时总是开着的 | `os/src/entry.S`、`os/src/main.rs` 的 `rust_main` | T1（规范行为）与 T4（胶水层不置位 SIE） |
| A2 | 内核代码运行时不引发异常，所以 trap 不重入。Rattle 证明内核没有未定义行为；它经 HAL 访问的物理内存由 `Platform::check` 限制在内核映像之后的帧区。打开分页后，内核地址空间把跳板页映射到跳板所在的帧（R、X），把 text（R、X）、只读数据（R）、数据与 BSS（R、W，内核栈在 BSS 里）以及到 `MEMORY_END` 的帧区（R、W）按原地址映射：`kernel_space` 的 `mapped` 子句证明了这一点，它作为 `Inv` 的一部分（`specs.space.KernelMap`）由 `boot` 建立、由 `trap` 和 `reap` 保持；每个活任务的空间把跳板页映射到同一帧（`Home` 的最后一项）。`stvec` 指向 `__kernel_trap` 时，若仍有内核态陷入，内核报告后关机。`trap_return` 写 `stvec` 之后到 `sret` 之前，以及 `trap_handler` 写 `stvec` 之前（函数序言），`stvec` 指向跳板；这两段代码只访问跳板页、TrapContext 页和内核栈，依据是上面的映射与 `Home` 中 TrapContext 页的映射，它们本身不引发异常靠审阅 | `os/src/platform.rs`、`os/src/entry.S`、`os/src/main.rs` | T4 |
| A3 | 胶水层按协议调用内核：`KERNEL` 初值为 `Kernel::EMPTY`（其中 `Sched::EMPTY` 满足 `specs.Idle`，没有任务的内存已分配），`kernel::boot` 只调一次，此时没有借出的页（HAL 的 `lent` 为 `None`），`Machine::user_sstatus` 的 SPP 位为 0（`rust_main` 清了它，`boot` 的前提 `UserMode m.user_sstatus`）；此后每次陷入先调 `kernel::trap`，把当前任务的 TrapContext 页（物理地址 `kernel::current_trap_frame`）作为 `&mut TrapContext` 借给它，这期间 HAL 的 `lent` 就是这一页的帧号（`specs.isolation.LentCurrent`）。胶水层用到的三个内核函数都有合约：`current_trap_frame` 返回当前任务的 `trap_frame * 4096`，`satp` 返回给定任务的根的 `satp` 值，`kernel_satp` 返回内核根的 `satp` 值；借出的页、`trap_return` 切换到的地址空间、`rust_main` 打开分页用的地址空间都依赖这三条合约。`trap` 返回后借用结束，再调 `kernel::reap`，此时没有借出的页，最后按返回的 `Next` 恢复任务或关机。`kernel::reap` 的 ghost 参数 `next` 就是这次 `trap` 的返回值。`lent` 的值由胶水层在每次调用入口给定：`boot` 和 `reap` 时为 `None`，`trap` 时为当前任务的帧；内核函数 `ensures` 里关于 `lent` 的部分只在一次调用内部使用。隔离不变式 `specs.isolation.Inv` 由 `boot` 建立，由 `trap` 和 `reap` 保持。`mem` 之外有三种写入：`kernel::trap` 运行时经借出的 `&mut TrapContext` 写当前任务的 TrapContext 页；两次调用之间，跳板写 TrapContext 页，用户态经 U 页写入。第一种由 `trap` 的 `entry` 子句覆盖，第二种只改 TrapContext 帧，引理 `iso_trap_write` 说明这样的写入保持 `Inv`；第三种只改低半区页映射的数据帧，`step_low` 与 `iso_step` 说明它保持 `Inv`。依据是：每个任务在页号模 2^27 不小于 2^26 的页上都没有 U 位（`HighKernel`），其余的页只映射分配器的帧，这些帧归这个任务的空间所有，而且不是任何空间或内核的页表。跳板依赖 TrapContext 页里偏移 256、272、280、288 处的 `sstatus`、`kernel_satp`、`kernel_sp`、`trap_handler` 四个字段：`sstatus` 的 SPP 位决定 `sret` 回到哪个特权级，其余三个决定下一次陷入用哪张页表、哪个栈、跳到哪里。`specs.isolation.Entry` 说每个活任务的页里 SPP 为 0，其余三个字段是内核根的 `satp`、`kernel_stack_top` 和 `trap_handler`；`Initial` 更进一步说 `sstatus` 字段就是 `user_sstatus`。四种情况分别由下面的合约保证。首次运行：`load_task` 经 `trap_context` 写下这四个值（A4 给出借用结束时它们在 `mem` 中的位置），它的 `initial` 子句保证装载后 `Initial` 成立，装载其他任务时也保持；`boot` 的 `entry` 子句保证返回时 `Initial` 与 `Entry` 都成立。当前任务：`trap` 要求 `Entry`；胶水层借出的 `ctx` 在进入时就是这一页的内容，`trap` 的 `context` 子句证明返回时 `ctx` 的四个字段不变，`kernel_root` 和 `machine` 也不变，所以这一页仍满足 `Entry` 的要求；`trap` 的 `entry` 子句再证明：任何与 `trap` 返回时的 `mem` 只在这一帧上不同、而这一帧的四个字段满足 `Entry` 的内存，都满足 `Inv` 与 `Entry`。返回后真实的内存正是这样的内存，因为经 `ctx` 的写入只落在这一帧。其他活任务：同一个 `entry` 子句也覆盖它们，证明里用到它们的页归各自的空间所有、`trap` 不碰别的空间（与 `others` 子句同一依据）。经过 `reap`：`reap` 要求 `Entry`，它的 `memory` 子句证明 `mem` 不变，`entry` 子句证明 `Entry` 仍成立。两次调用之间还有两种写入：跳板在下一次陷入时向这一页写通用寄存器、`sstatus` 和 `sepc`，不写偏移 272 到 295，写入的 `sstatus` 来自从 U 态陷入时的硬件，SPP 为 0；用户态只经低半区的 U 页写入，碰不到 TrapContext 页（它只由高半区的页映射，且没有 U 位）。所以下一次进入 `trap` 时 `Entry` 成立，这一步由胶水层保证，引理 `iso_trap_write` 说明跳板的写入也保持 `Inv`。跳板也恢复 `sepc` 和通用寄存器 x1 到 x31，它们只影响用户程序在自己的空间里做什么。合约覆盖了其中两处：`load_task` 的 `start` 子句保证新任务的 x2（栈指针）是它的栈顶（`heap_bottom`）；`trap` 的 `resume` 子句保证系统调用之后 `sepc` 加 4，其他陷入原因不改 `sepc`。首次运行的入口等于 ELF 入口这一点由 `loader::load` 的 `loaded` 子句和 `load_task` 的代码给出，`Task` 不记录入口，所以没有写进合约；入口与栈指针在 `boot` 里装载其他任务时保持不变，依据与 `Initial` 相同，也没有写进合约。跳板在每次写 `satp` 后执行不带参数的 `sfence.vma`，`rust_main` 打开分页时也执行，所以回到用户态时 MMU 按 `mem` 中的当前页表翻译；所有 `satp` 的 ASID 都是 0，正因为每次全量刷新才没有问题 | `kernel/src/kernel.rt` 的 `requires`；`os/src/main.rs`、`os/src/trap.S` | T4（调用协议、`sfence.vma`）与 T1（MMU 按页表翻译和检查 U 位） |
| A4 | HAL 的实现满足 `kernel/src/hal.rt` 里的合约。这些合约是公理：`Hal` 的 ghost 成员 `mem` 描述内核映像之后的帧区，其余地址的值合约不使用；`read_u64` 返回 `mem` 在该地址的值，`write_u64`、`write_u8`、`zero_page` 按 `specs.paging` 的 `store`、`store_byte`、`clear` 改变 `mem`，`read_u8` 返回 `byte`（u64 的第 `a % 8` 个字节，`octet`），控制台、`time` 和定时器的调用不改变 `mem`；`trap_context` 只改变目标所在那一帧，借用结束时这一帧就是返回引用最终的值：偏移 `8 * j` 处是 `x[j]`，256、264、272、280、288 处依次是 `sstatus`、`sepc`、`kernel_satp`、`kernel_sp`、`trap_handler`。ghost 成员 `clock` 是下一次调用时 `time` CSR 的值，`time` 返回它。ghost 成员 `lent` 是胶水层此刻借出的 TrapContext 页的帧号，没有借出时为 `None`；每个方法都不改变 `lent`，每个访问内存的方法（`read_u64`、`read_u8`、`write_u64`、`write_u8`、`zero_page`、`trap_context`，以及按物理地址读内存的 `console_write_phys`，它还要求不跨页）都要求它访问的帧不是 `lent`。经借出的 `&mut TrapContext` 写入的内容不进 `mem`，它们只落在 `lent` 那一帧，而不变式表明这一帧不是任何页表。胶水层用裸指针实现这些方法，物理地址在帧区内按原地址映射，`Platform::check` 把每次访问限制在内核映像之后的帧区 | `kernel/src/hal.rt`、`os/src/platform.rs` | T4（HAL 的实现）与 T2（它调用的 SBI） |
| A5 | 部署代码按 `scripts/build-kernel.sh` 组装：生成的 kernel crate 编成库，胶水层编成可执行文件并链接它 | `scripts/build-kernel.sh` | T3 |
| A7 | 浮点和向量单元关闭：内核和用户态都在 `FS = VS = Off` 下运行，陷入路径不保存浮点寄存器。实测 21 个 ch4 用户测例和内核映像里都没有浮点指令；QEMU virt 默认 CPU 的 ISA 字符串是 `rv64imafdch_…`，没有 V 扩展。用到浮点的用户程序会收到非法指令陷入并被杀掉，内核里出现浮点指令会经 `__kernel_trap` 报告后关机 | `os/src/entry.S`、`os/src/main.rs` | T1 与 T4 |
| A8 | 硬件不写页表：`map` 写的每个叶子 PTE 都置了 A 和 D 位（`specs.paging.leaf_pte`），指向下一级的 PTE 不是叶子。按规范，硬件只在 A 或 D 为 0 时才把它们写成 1（Svadu），否则访问引起缺页（Svade），所以这些 PTE 在硬件眼里不会变，HAL 的 `mem` 模型与真实内存一致。M2 的合约不提 A、D 位。证明把叶子的值定为 `leaf_pte`，所以只从代码里去掉这两位会让证明失败；但若同时从 `leaf_pte` 里去掉，验证仍会通过，所以这一点靠这一条和审阅 | `kernel/src/page_table.rt`、`kernel/specs/Paging.antt` | T1 |
| A9 | 只有启动 hart 进入内核：OpenSBI 的 `fw_dynamic` 只让启动 hart 进入下一阶段，其余 hart 停在 HSM 中，而胶水层从不调用 SBI HSM；`scripts/run-qemu.sh` 不给 `-smp`，QEMU virt 默认只有一个 hart。`static mut KERNEL` 和 `static mut PLATFORM` 各只有一个活引用、`&mut TrapContext` 是独占的，这几点都依赖它 | `os/src/main.rs`、`scripts/run-qemu.sh` | T2 与 T4 |

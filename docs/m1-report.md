# M1 回报：ch4 内核转成 Rattle，在 QEMU 上启动并通过 ch4 测例

日期 2026-12-21。分支 `mingyang91/m1-boot`，PR 2。工具链仍是社区构建的 `rattle-3237c1496`，没有自举，也没有编译 rattle 或 AnTT。

时间分两种记录：代理墙钟是从开始做这一项到它完成的时间（没有人参与编码）；机器墙钟是命令本身的耗时。M1 从 18:00 开始，18:25 内核首次在 QEMU 上通过全部 ch4 测例，18:41 按独立审阅改完胶水层。各项交织进行，下面的代理墙钟按提交时间和文件时间估出，误差在两三分钟以内。

## 总览

五项都通过，没有遇到 Rattle 做不到的事，两项预算都远低于 80%。

| 项 | 结果 | 代理墙钟 | 机器墙钟 | 代码 | 提交 |
| --- | --- | --- | --- | --- | --- |
| 1 ch4 内核转成 `.rt` 并验证 | 通过 | 约 10 分钟（另有约 10 分钟读参考实现和测例、试 Rattle 的特性） | 冷启动验证 22 秒（证明的关键路径 4.7 秒），改一处后重新验证 2.0 秒 | `kernel/` | `85dc503` |
| 2 rt2rs 补齐 M1 的形式 | 通过 | 约 8 分钟 | 擦除、往返检查加编译两个 crate 约 2 秒 | `tools/rt2rs/`、`scripts/rt2rs-check.sh` | `85dc503` |
| 3 平台垫片与胶水层 | 通过；独立审阅后已按意见修改 | 编写约 5 分钟，按审阅修改约 6 分钟 | 构建内核映像约 2 秒 | `os/src/`、`scripts/build-kernel.sh` | `85dc503`、`ac958ed` |
| 4 QEMU 启动并跑通 ch4 测例 | 通过：ch2b 5/5、ch3b 4/4、ch4b 5/5、ch4 16/16 | 约 4 分钟（含构建测例的脚本） | `scripts/run-qemu.sh` 全程约 5 秒，其中构建测例 1.5 秒，QEMU 运行约 3 秒；CI 上整个作业 45 秒 | `scripts/build-user.sh`、`scripts/run-qemu.sh`、`.github/workflows/qemu.yml` | `85dc503`、`269d7fa`、`7dd18e9` |
| 5 增量验证与反例 | 通过：25 个反例全部验证失败 | 约 3 分钟 | 25 个反例共 56 秒 | `mutants/`、`scripts/mutants.sh` | `d952de6` |

另外，`TRUST.md`、`AGENTS.md`、预算注释和 README 的更新在 `7dd18e9`、`94570f1`、`ac958ed`。M0 的探针 klog 和 ktrap 已并入内核（`fmt`、`sched`），从仓库中删除；sv39 探针保留到 M2。

## 1. 内核

`kernel/` 是一个 Rattle crate，共 13 个模块。`config` 是常量；`hal` 是胶水层实现的 `Hal` trait 和启动时传入的 `Machine`；`trap` 是 `TrapContext` 和陷入原因；`fmt` 是从探针一并来的行缓冲写入；`log` 是内核消息；`sched` 是从探针二并来的调度状态；`frame` 是位图帧分配器；`page_table` 是经 HAL 读写物理内存的 Sv39 页表；`elf` 是手写的 ELF64 程序头解析；`space` 是内核与任务的地址空间以及 mmap、munmap、sbrk 和用户内存访问；`syscall` 是 ch4 的八个系统调用；`kernel` 是持有全部状态的 `Kernel` 对象和胶水层调用的三个入口 `boot`、`trap`、`reap`。

设计要点都已落实。全局状态收在 `Kernel` 里，没有 UPSafeCell，也没有 `lazy_static`；陷入处理是 run-to-completion，单内核栈，没有 `__switch`；内核不用堆，任务表、系统调用计数、帧位图都是定长数组；`kernel::trap` 借用当前任务的 TrapContext 页，退出任务的整个地址空间（包括 TrapContext 页）由 `kernel::reap` 在 `trap` 返回之后释放；unmap 后变空的第 0 级和第 1 级页表页立即释放；SBI 只用 BASE、DBCN、TIME、SRST。六个外部依赖都换成了自己的代码：riscv 的 CSR 访问和 sbi-rt 进了胶水层，buddy 分配器换成位图帧分配，bitflags 换成常量，xmas-elf 换成 `elf` 模块，lazy_static 换成 `Kernel` 对象。

验证分两种方言。`fmt` 和 `sched` 用普通 Rattle，带合约：`push_hex`、`push_bytes` 的结果与未改动字节；`pick` 在 32 个任务上的轮转选择；`admit`、`start`、`switch`、`reap` 维持调度不变式（当前任务唯一在运行、未退出的任务都有内存、退出的任务保持退出、待回收的内存属于退出的任务）。其余模块在文件开头写 `#![dialect(Rust)]`，溢出和越界在运行时 panic，内存安全由 Rattle 自动证明，没有合约。两种方言之间的关键衔接是 `kernel::trap` 和 `kernel::reap`：它们本身在 Rust 方言里，却带着 `requires { AtTrap }`、`ensures { Handled }` 和 `ensures { Resumable }`，这样调度不变式从一次陷入传到下一次。`boot` 的加载循环需要一个循环不变式（`Idle`），其余都由默认策略证明。

手写的证明只有两处。一处是 `pick` 的"没有就绪任务"子句：在 32 个任务上，策略找不到"每个任务都在第 `(i + 31 - from) % 32 + 1` 步被扫过"这个见证，写了 4 行。另一处是 specs 里的 `exited_unless`：既不就绪也不在运行的任务已经退出，需要对枚举分情况，写成引理加进默认策略。M0 的探针二只有 3 个任务，策略靠穷举就过了，扩到 32 个后需要这两处。

## 2. rt2rs

新增四种形式，往返检查仍逐词法单元相等，单元测试从 5 个增加到 8 个。

第一，多文件 crate：`scripts/rt2rs-check.sh` 把每个 `.rt` 文件按原路径擦除到 `target/gen/CRATE/`，`mod x;` 原样保留，每个 crate 再单独编成 riscv 的库。第二，ghost 参数。实测 Rattle 的 ghost 参数是签名里的一个子句（`ghost next: { types.sched-Next }`），调用处的代码不传它，取值写在调用方的 `Invariants.antt` 里，所以只在定义处擦除，调用处没有东西可擦。内核的 `reap` 和 sv39 探针的 `alloc_table`、`link_mid` 都改用了真正的 ghost 参数，M0 的 `_root` 变通已经去掉。第三，`impl Model for T { .. }`（含泛型）整块擦除，连同 `use ..::marker::Model;`。第四，`#[derive(..)]` 里的 `Drop` 及相邻的一个逗号，只派生 `Drop` 时删掉整个属性；内核的 `Sched` 和 `TrapContext` 是普通 Rattle 的线性类型，用到了它。

另外发现 `.rt` 文件不接受 `#![no_std]`，而独立编译的内核 crate 必须有它。`rt2rs erase --root` 因此在 crate 根的开头写入这一个属性，`check --root` 按这个固定头部核对，其余仍逐词法单元比较。删除注解时只在两边都是标识符字符时补空格，所以 `#[derive(Clone, Drop)]` 擦成 `#[derive(Clone)]`。

## 3. 平台垫片与胶水层

| 文件 | 行数 | 做什么 |
| --- | --- | --- |
| `os/src/entry.S` | 32 | 关 S 态中断、关浮点和向量单元、设 `stvec`，设栈后调用 `rust_main`；64 KiB 内核栈；内核态陷入入口 `__kernel_trap` |
| `os/src/trap.S` | 67 | 跳板 `__alltraps`、`__restore` |
| `os/src/linker.ld` | 64 | 映像布局，所有段都显式列出 |
| `os/src/main.rs` | 250 | 全局 `Kernel` 与 `Platform`、启动、陷入路径、返回用户态、panic |
| `os/src/platform.rs` | 119 | `Hal` 的实现：物理内存、DBCN、`time`、TIME、应用表 |
| `os/src/sbi.rs` | 65 | BASE、DBCN、TIME、SRST |
| `scripts/build-kernel.sh` 中的 `link_app.S` 生成 | 12 | 把用户测例放进映像，写出应用表 |

共 609 行（审阅前是 558 行）。每个文件都登记在 `TRUST.md` 第四条的胶水登记表里。

独立审阅（只读的 claude worker，没有看设计结论）的结论是：在当前配置下没有必然出错的问题，陷入的保存恢复与 `TrapContext` 布局逐字段一致，SBI 的扩展号和功能号正确。按意见的处理如下。

- **F1**：`entry.S` 的第一批指令就清 `sstatus.SIE`、把 `FS` 和 `VS` 置为 Off；进入用户态用的 `sstatus` 显式清 SPP、SIE、FS、VS，并置 SPIE。浮点我选了"关掉"而不是"补保存恢复"，理由有三：实测 21 个测例和内核映像里都没有一条浮点指令；关掉后用浮点的用户程序会收到非法指令陷入并被杀掉，内核里出现浮点指令会停机报告，两种情况都看得见；`TrapContext` 的布局因此不变。这一条记为 `TRUST.md` 的 A7。
- **F2**：`stvec` 从 `_start` 的第一批指令起就指向 `__kernel_trap`，启动期间的异常会打印 `scause`、`sepc`、`stval` 后关机，不再跳回 `_start`。
- **F3**：链接加 `--orphan-handling=error`。lld 把 `.comment`、`.riscv.attributes`、`.symtab`、`.strtab`、`.shstrtab` 也算作孤儿段，所以链接脚本把它们逐个列出，调试段丢弃。readelf 的核对见下文。
- **F4**：kernel crate 在 M1 里没有合约保证 `kernel::trap` 期间不经 HAL 写当前 TrapContext 页，因为 HAL 还没有物理内存的 ghost 模型。我把它写成 `TRUST.md` 第四条下的前提 A6，并写明它目前靠什么结构成立（这一页没有 U 位，而经 HAL 写用户内存的路径都要求 U 位；`mmap` 只映射新分配的帧）。`trap_handler` 的 SAFETY 注释指向 A6。M3 给 HAL 加上内存模型后改成合约。
- **已改的建议项**：S1（应用表改用 exposed provenance 读取）；S2、S3（panic 和内核态陷入直接经 DBCN 打印完整消息、位置和三个 CSR）；S5（断言 `__alltraps` 在跳板起点、跳板不超过一页，设 `stvec` 和跳转合成一个 `asm!` 块）；S7（`.noaltmacro`）；S8（栈按页对齐）；S10（读 CSR 的 `asm!` 加 `nomem, nostack`）；S11（SRST 返回后 `wfi`）；S12（每个应用都有精确的起点和终点）；S13（没有应用时构建失败）；S14（去掉了 `hex`，改用 `core::fmt`）；S15（指令访问错误归入缺页）。
- **没改的建议项**：S4（`trap_handler` 序言运行时 `stvec` 仍是跳板）只加了注释说明这个窗口，因为序言只写内核栈，而内核栈有映射；把 `__kernel_trap` 写进 `TrapContext` 会改变 `trap.S` 与 `trap.rt` 共同依赖的布局，不值得。S6（每次返回用户态都执行 `fence.i`）保留，因为它总是正确的，将来加入 exec 时也不必挪动。S8 的保护页没有加，因为启动阶段分页关闭，保护页只在陷入路径上起作用，而实测栈深 616 字节，离 64 KiB 很远。S9（DBCN 返回成功但写 0 字节时会一直循环）在注释里说明，OpenSBI 写完 UART 才返回。S10 中 `ecall` 的 `asm!` 保留默认内存语义，没加 `nostack`，因为它不影响正确性。

审阅者无法判断的几点，实测如下。

- OpenSBI 1.8.1 进入内核时 `sstatus = 0x8000000200006000`：SD = 1，UXL = 2，FS = 3（Dirty），VS = 0，SPP = 0，SPIE = 0，SIE = 0。所以 F1 中 FS 的问题在修改前是现存的：用户态本可以使用浮点寄存器，而陷入路径不保存它们，只是测例恰好不用浮点。SIE 的问题当时不会触发。这次打印是临时加的，测完已删除。
- 浮点指令：用 `llvm-objdump --mattr=+f,+d,+c` 反汇编，21 个用户测例合计 0 条，内核映像 0 条。
- readelf（修改后）：装载的段只有 `.text`（`0x80200000`，`0x60d0`）、`.rodata`（`0x80207000`）、`.data`（`0x80208000`，含 21 个测例和 `Kernel` 对象，`0x7e880`）、`.bss`（`0x80287000`，`0x10001`，按 4096 对齐，开头是 64 KiB 内核栈）。三个 LOAD 段都在 [`0x80200000`, `ekernel` = `0x80298000`) 之内。`__alltraps` 与 `strampoline` 同为 `0x80201000`，跳板长 190 字节。
- 内核栈实测最大深度：616 字节，修改前后和 CI 上都是这个数，已写进 `TRUST.md` 的栈上界一节。审阅者按源码估计陷入路径 2 到 4 KiB；实际更小，因为 `-O` 内联后栈帧很少。启动路径是在涂花纹之前开始的，涂花纹从 `rust_main` 当时的栈指针往下留了 64 字节，所以这个数也覆盖了 `boot`。
- QEMU 默认 CPU 的 ISA 字符串是 `rv64imafdch_zic64b_…`，没有 V 扩展；`VS` 位仍然显式置 Off。

## 4. QEMU 与测例

最终用的是 FEVM 上的系统 QEMU：`/usr/bin/qemu-system-riscv64`，QEMU 10.2.1（Debian 1:10.2.1+ds-1ubuntu3.4），`-bios default` 取系统 opensbi 包（1.8.1-1）的固件，启动横幅为 OpenSBI v1.8，SBI 3.0。M0 时解到 `~/rattle-exp/debs/qemu` 的那份已删除。CI 的 Ubuntu 镜像装的是同样版本的 `qemu-system-riscv` 和 `opensbi`，结果完全一致。

`scripts/build-user.sh` 按固定提交号取参考仓库：测例 `LearningOS/rCore-Tutorial-Test-2025S@e9dc7d5`，检查器 `LearningOS/rCore-Tutorial-Checker-2025S@56e1e71`。它用检查器自带的离线依赖（`vendor/user-vendor`）和 `user-Cargo.lock`，以 `nightly-2024-05-02` 构建，所以构建不需要访问 crates.io。像检查器一样，它给测例和模式里的每个 "OK"、"passed" 加上随机后缀，内核没法自己打印出这些字样。仓库里没有复制任何测例源码。参考仓库是 `LearningOS/2025s-rcore-mingyang91`（不在 `mingyang91` 名下），只读。

`scripts/run-qemu.sh` 构建测例和内核，在 QEMU 上启动，把串口输出交给检查器的 `ch2b.py`、`ch3b.py`、`ch4b.py`、`ch4.py`，四个都要通过。ch4 一次运行 21 个测例（ch2b、ch3、ch4 三章，即检查器 `make test CHAPTER=4` 运行的那组）：`ch4.py` 16/16，`ch4b.py` 5/5，`ch3b.py` 4/4，`ch2b.py` 5/5。三个故意出错的测例（`ch2b_bad_*`）和三个应当触发缺页的测例（`ch4_mmap1`、`ch4_mmap2`、`ch4b_sbrk` 的末尾）都按预期被内核杀掉。关机时帧分配器里还有 84 个帧在用，正好是内核页表本身，说明 21 个任务的地址空间都被 `reap` 完整释放了。

## 5. 增量验证与反例

`bazel build //kernel //probes/...` 冷启动 22 秒，改一个模块后 2.0 秒。`scripts/mutants.sh` 现在按文件路径找到所属 crate；25 个反例全部验证失败，共 56 秒。内核的 13 个反例包括：十六进制位大写、低位在前、少写一位、`push_bytes` 只复制第一个字节；选中已退出的任务、扫描漏一个任务、退出任务的内存永不回收、yield 结束任务、回收了正在运行的任务的内存、第一个任务启动时没有置为运行、加载的任务没有内存；`trap` 中把当前任务改成 0、`reap` 释放了内存却不清除待回收标记。其余 12 个是 sv39 探针的。

合约的覆盖范围要说清楚。`boot` 的合约不保证应用都被加载，所以"跳过 `admit`"这样的反例不会被拒绝（它会让内核直接关机），我没有把它列为反例。页表、地址空间、ELF 解析和系统调用只证明了内存安全，没有功能合约；这些是 M2 到 M4 的内容。

## 预算读数（bca 2.6.0）

代码 20,802 / 200,000（10.4%）；其他 6,260 / 20,000（31.3%）。计数口径已由主人确认，写在 `scripts/budget.py` 开头：`.rt` 复制成 `.rs` 后用 bca 计数；`.antt` 和 bca 不认识的文件用最小词法计数器；生成的 `.rs` 不提交，因此不计；rt2rs 是 Rust，计入代码。反例表 `mutants/*.tsv` 仍计入"其他"，主人对这一点没有单独回答，按现状保留；现在两个表共 1,064 个 token，约占"其他"的 5%。

| 类别 | 文件与读数 | 小计 |
| --- | --- | --- |
| 代码：内核源码 | `kernel.rt` 1,324，`space.rt` 2,003，`page_table.rt` 1,141，`syscall.rt` 852，`sched.rt` 701，`elf.rt` 538，`frame.rt` 453，`fmt.rt` 426，`hal.rt` 278，`log.rt` 250，`config.rt` 96，`trap.rt` 77，`lib.rt` 58 | 8,197 |
| 代码：内核规格与证明 | `specs/Lib.antt` 922，`proofs/Invariants.antt` 491，`proofs/Lib.antt` 204 | 1,617 |
| 代码：胶水层 Rust | `os/src/main.rs` 1,521，`platform.rs` 733，`sbi.rs` 323 | 2,577 |
| 代码：sv39 探针 | `src/lib.rt` 1,524，`specs/Lib.antt` 1,914，`proofs/Lib.antt` 258，`proofs/Invariants.antt` 168 | 3,864 |
| 代码：rt2rs | `tools/rt2rs/src/main.rs` | 4,547 |
| 其他：汇编与链接脚本 | `os/src/entry.S` 90，`trap.S` 290，`linker.ld` 290 | 670 |
| 其他：脚本 | `budget.py` 1,439，`prefetch-bazel.py` 880，`fetch-toolchain.sh` 510，`build-user.sh` 350，`mutants.sh` 292，`rt2rs-check.sh` 196，`build-kernel.sh` 193，`run-qemu.sh` 97 | 3,957 |
| 其他：反例表 | `mutants/kernel.tsv` 513，`mutants/sv39.tsv` 551 | 1,064 |
| 其他：CI 与构建配置 | 工作流 `budget.yml` 174、`qemu.yml` 143、`rt2rs.yml` 75；`MODULE.bazel` 34，两个 `BUILD.bazel` 41，`.bazelrc` 29，`.gitignore` 27，`Cargo.toml` 18，`Cargo.lock` 14，`budget.toml` 9，`.bazelversion` 5 | 569 |


## 仍待决定或待办的事

- 反例表计入"其他"预算是否合适，主人尚未回答，按现状保留。
- `TRUST.md` 的 A6（`kernel::trap` 期间不经 HAL 写当前 TrapContext 页）目前是前提，计划在 M3 改成合约。
- sv39 探针的合约在 M2 移进内核的页表模块后，探针删除。

## 按实测重估 M2 到 M4

M0 时我估计 M1 要 3 到 5 天，实际代理墙钟约 40 分钟，差了两个数量级。原因有三：默认策略能自动证明的东西比预想的多得多，Rust 方言让大部分模块的内存安全不用写一行证明，单次验证只要一两秒，所以迭代几乎没有等待。M2 到 M4 的难点在于功能合约，工作性质和 M1 不同，下面的估计因此放得比 M1 的实测宽。单位仍是代理墙钟，机器时间可以忽略。

M2（页表的 Sv39 模型、树不变式，以及 map、unmap、translate 的合约）：2 到 4 小时。sv39 探针的规格和帧引理可以直接移过来，但有三件新事情。第一，HAL 要有物理内存的 ghost 模型：`Hal` trait 加一个 ghost 成员，例如帧号到 512 个 PTE 的映射，读写方法的合约用它表述，探针里的定长数组换成这个模型。trait 上的 ghost 成员 Rattle 支持，但我还没有在带 `&mut self` 读写的 trait 上试过。第二，`page_table` 要从 Rust 方言改回普通 Rattle，溢出和越界变成证明目标。第三，unmap 后立即回收中间页表，需要"表为空"的判定，以及帧位图与可达性之间的双向关系；M0 只要求"可达则已用"。

M3（mmap、munmap、sbrk 的合约与隔离性，用户缓冲区的翻译与权限）：3 到 6 小时。最难的是隔离性：不同任务的地址空间、内核地址空间和空闲帧两两不相交，这是一个横跨整个 `Kernel` 的全局不变式，需要帧分配器的合约（`alloc` 交出空闲帧、`free` 收回已用帧）和每个地址空间的帧归属。A6 也在这里改成合约。

M4（调度与系统调用分发的合约、ELF 解析的合约、反例与 QEMU 对照）：2 到 4 小时。调度部分已有合约，分发要补上探针二里那种效果合约（`sepc` 加 4，各调用写回 `a0` 的值）；ELF 解析是有界的字节解析，合约是"返回的段落在文件之内、与程序头一致"；反例要相应增加。

合计 7 到 14 小时。风险主要有两个。一是 AnTT 的步数上限：M1 里没有碰到，但功能合约下的目标会比内存安全的目标大得多，`space.rt` 这样的长函数可能要拆。二是全局隔离不变式在 Rattle 里的表达方式，这是 M3 开始时最先要试的事。预算方面，M2 到 M4 估计再加 2 万到 4 万个代码 token（主要是规格和证明）和 2,000 到 4,000 个"其他" token（主要是反例表），两项都会留在 30% 以下。每个里程碑结束时内核仍必须在 QEMU 上启动，CI 的 `qemu` 工作流会在每个 PR 上检查这一点。

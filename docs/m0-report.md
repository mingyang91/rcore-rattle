# M0 回报：工具链、三个探针与 rt2rs 最小版

日期 2026-12-21。分支 `mingyang91/m0-probes`。工具链固定上游 `anthropics/rattle@3237c1496`，用社区构建 `suryarajendhran/rattle-builds` 的 `rattle-3237c1496`，没有自举，也没有编译 rattle 或 AnTT。

时间分两种记录：代理墙钟是从开始做这一项到提交的时间（这次没有人参与编码，所以"人力时间"即代理墙钟）；机器墙钟是命令本身的耗时。全部工作从 16:23 开始，最后一个探针提交于 17:37。

## 总览

五项都通过，没有遇到 Rattle 本身做不到的事。

| 项 | 结果 | 代理墙钟 | 机器墙钟 | 代码 | 提交 |
| --- | --- | --- | --- | --- | --- |
| 1 工具链与 hello | 通过 | 约 44 分钟，其中约 30 分钟耗在网络上 | 下载 47 秒，拷贝约 2 分钟，安装 4 秒，首次验证构建 12 秒 | `scripts/fetch-toolchain.sh`、`scripts/prefetch-bazel.py` | `5a124b6` |
| 2 探针一（只依赖 core） | 通过 | 约 6 分钟 | 增量验证 1.2 秒，冷启动 33 秒 | `probes/klog/` | `5a124b6` |
| 3 探针二（run-to-completion trap） | 通过 | 约 6 分钟 | 增量验证约 1.8 秒 | `probes/ktrap/` | `f6d5193` |
| 4 探针三（Sv39 map 与帧引理） | 通过 | 约 12 分钟（叶子写入加帧引理 5 分钟，带分配的完整 map 7 分钟） | 增量验证约 2.5 秒 | `probes/sv39/` | `82a0ff4`、`8f17ebf`、`53f9671` |
| 5 rt2rs 最小版 | 通过 | 约 3 分钟 | 擦除、往返检查加 rustc 共 1 秒 | `tools/rt2rs/`、`scripts/rt2rs-check.sh`、`os/src/lib.rs` | `f8e8161` |

三个探针共 25 个反例（`mutants/*.tsv`），`scripts/mutants.sh` 逐个套用后都验证失败，用时 52 秒。全部探针一起验证 `bazel build //probes/...` 冷启动约 13 秒。

## 1. 工具链

FEVM 直连 GitHub、static.rust-lang.org 和 crates.io 只有每连接 13 到 60 KB/s，而且 IPv6 会挂住；Ubuntu 镜像（清华、cn.archive）有 30 MB/s。最初直接在 FEVM 上 `git clone` 上游，10 分钟只拿到 21 MB，于是改为在 Mac 上下载、校验后经局域网拷过去。

实测机器耗时如下。Mac 下载三个发布文件（共 650 MB）47 秒，克隆上游 18 秒。经局域网拷到 FEVM：rattle 二进制归档 75 MB 用 23 秒，上游 `.git` 171 MB 用 64 秒，`checked.tar.gz` 548 MB 用 22 秒，Bazel 下载缓存 381 MB 用 12 秒。`fetch-toolchain.sh install`（再校验三个归档和三个二进制的 SHA-256 并解开 3.0 GB 的 checked）4 秒。早先有一次 rsync 只跑出 0.3 MB/s，原因是同时有 Mac 端下载；`ssh fevm` 本身走的是局域网地址，不是 Tailscale。

Bazel 的用途只是驱动证明：`rattle_library` 规则是运行 Rattle 证明步骤的唯一途径，`rattle build` 不经 Bazel 时只能做不带证明的构建。上游 `MODULE.bazel` 把 AnTT 声明为 Rust crate，所以分析阶段要拿到 rules_rust 的工具链和 AnTT 的 15 个 crate，但 `--define checked=take` 下不会执行任何 rustc 或 AnTT 编译动作：上游 `cat` 示例的首次构建共 59 个动作，全是 Rattle 的步骤和从 checked 取结果。下载缓存由 `scripts/prefetch-bazel.py` 按上游锁定的哈希在 Mac 上准备（BCR 注册表文件、29 个模块归档及其补丁、AnTT 的 crate、Rust 工具链的 x86_64 部分），共 381 MB。剩下 rules_rust 内部的一个 crate（tinyjson）由 Bazel 在 FEVM 上经 rsproxy.cn 镜像取得，内容按哈希校验。

FEVM 没有 gcc，而 Bazel 的 C 工具链自动配置需要它。我用 `apt-get download` 取了 gcc 15 的 deb，用 `dpkg-deb -x` 解到 `~/rattle-exp/gcc`，经 `--repo_env=CC=...` 交给 Bazel，没有用 sudo，也没有改系统。本机选项（下载缓存、CC、并行度 16、`nice -n 10`）写在不提交的 `user.bazelrc` 里。

hello 示例是上游的 `//tests/programs/cat`：`echo hello | bazel run //tests/programs/cat` 首次构建 11.8 秒，输出 `hello`。本仓库作为独立 Bazel 模块（`MODULE.bazel` 加 `local_path_override` 指向 `third_party/rattle`）的第一次构建 33 秒，其中大部分是分析阶段。

## 2. 探针一：只依赖 core 的 crate

`probes/klog/src/lib.rt` 实现 ch1 设计里的 `log::rank`、`log::enabled`、`fmt::hex_char` 和 `fmt::push_hex`。`push_hex` 把一个 `u64` 的 16 个十六进制位写进 `[u8; 128]` 行缓冲的 `at` 处，合约说明返回值是 `at + 16`、每一位是 `specs.hex_digit value j`、缓冲区其余字节不变。crate 的 `BUILD.bazel` 没有依赖，只链接 `core`，所以不需要"验证构建带 std"的退路。

证明只写了一个循环不变式（`proofs/Invariants.antt`），其余由默认策略加 `at_set_same`、`at_set_other`、`lengths` 三组引理完成。4 个反例（大写字母、少写一位、低位在前、级别比较差一）都被拒绝。

## 3. 探针二：run-to-completion 的 trap 处理

`probes/ktrap/` 建模三个任务的定长任务表、yield（124）和 exit（93）两个系统调用以及时钟中断。按主人 12-21 的三条决定：

1. `handle(&mut Kernel, Cause) -> Next` 在函数内可变借用当前任务的 TrapContext（`let ctx: &mut TrapContext = &mut k.ctx[current]`），不由垫片按值拷进拷出。任务 exit 时，`handle` 只把它记进 `k.reaping`，它的页由 `reap` 在 `handle` 返回后释放。`handle` 的合约写明 `new.live ≡ old.live`，即借用期间没有任何页被回收；`trap = handle; reap` 的合约写明退出任务的页在一次陷入结束时已释放。
2. 内核态关中断、trap 不重入，写成 TRUST.md 的公理 A1、A2，分属 T1 与 T4；垫片持有唯一 `&mut Kernel` 写成 A3。
3. 页表中间页的回收在本探针里不涉及。

证明的性质是：`trap` 进入时 `AtTrap`（当前任务唯一在运行、未退出的任务都还有页、没有待回收的页），返回 `Run(n)` 后 `AtTrap` 对任务 `n` 再次成立，返回 `Shutdown` 时全部任务都已退出；任何已退出的任务保持退出，所以不会再被选中；只有当前任务的 TrapContext 页被写，ecall 后 `sepc` 加 4，yield 返回 0，未知调用返回 -1。只写了 `pick` 的一个循环不变式，其余全部自动证明。9 个反例都被拒绝，其中包括"在 `handle` 里就释放页"和"写了别的任务的页"。

## 4. 探针三：Sv39 map 与帧引理

按 12-21 的修改，探针三在 Rattle 里随 map 的合约证明，没有在 AnTT 里另建独立模型（我此前没有写过那种独立模型）。`probes/sv39/specs/Lib.antt` 定义 Sv39 的 PTE 字段、三级下标、一步下行 `down`、两级表 `table1`、`table0` 和翻译 `translate`；合约和引理都用这同一组定义。物理内存是 `Phys { frames: [[u64; 512]; 8], used: [bool; 8] }`。

代码分五个函数：`next_table` 解析指针 PTE；`alloc_table` 取一个未用的帧、清零并标记已用；`link_root`、`link_mid` 把一个无效槽位指向新表；`set_leaf` 写叶子；`map` 依次调用它们，路径上遇到有效但不是表的 PTE 或没有空闲帧时拒绝。`map` 的合约是：返回 `true` 时目标页翻译为新的叶子 PTE；任何其他 27 位虚拟页的翻译不变；树不变式 `Tree` 保持。`Tree` 是"互不共享"的路径形式：到达同一张表的两条路径走的是同一条路，根不被任何路径到达，第 1 级表不是任何路径的第 0 级表，被到达的表都标记为已用。

帧引理 `frame_lemma` 陈述为：若虚拟页的翻译路径读不到帧 f 的槽位 i，则往该槽位写任何值，这个页的 `translate` 不变。它和 `entry_write`、`replace_unread`、`fresh_frame`、`at_replicate` 都证明在 specs 里。手写证明只有 `alloc_table` 的 `fresh` 一个目标和 specs 里的这几条引理，其余（包括 `map` 把五步串起来的论证和树不变式的保持）都由默认策略完成。12 个反例都被拒绝，其中包括"新表不清零""新表不标记已用""取了已用的帧""去掉 `Tree` 前提""第 0 级表可以是根"。

模型的简化写在 TRUST.md 的转写清单里：没有大页（第 2、1 级遇到叶子即无翻译），翻译结果取叶子 PTE 本身，不检查 U、A、D、G 位，只有 8 个帧。`others` 子句必须限定 `other < 2^27`，因为更大的页号与低 27 位相同的页共用路径；第一次写漏了这个界，Rattle 拒绝了它。

## 5. rt2rs 最小版

`tools/rt2rs`（Rust，无依赖）有两个命令。`erase` 删除 `requires`、`ensures`、`total_if`、`panics_only_if` 子句、`prove! { .. };`、三种 ghost 形式以及 Rattle 专有属性（`#![dialect]`、`#![targets]`、`#[total]` 等），整行只剩空白时连行删掉，其他内容（含注释）原样保留。`check` 对比生成的 `.rs` 与 `.rt` 去掉注解后的词法单元序列，必须逐个相等。`scripts/rt2rs-check.sh` 对三个探针都做擦除和往返检查，再用 `rustc --edition 2024 --target riscv64gc-unknown-none-elf -O -D warnings` 编译手写的 crate 根 `os/src/lib.rs`（`#![no_std]` 加三个 `#[path]` 模块），全部通过。故意改动生成文件里的一个运算符或插入一个子句，`check` 都会报错。

途中发现三件事。第一，`.rt` 文件不接受 `#![no_std]`（Rattle 报 unknown attribute），所以 `#![no_std]` 放在手写的 crate 根里，rt2rs 只删不加。第二，只在合约里用到的参数擦除后成了未使用参数，`-D warnings` 拒绝；M0 里把它们命名为 `_root`，M1 应让 rt2rs 支持真正的 ghost 参数（在定义和调用两处同时擦除）。第三，`impl Model`、`#[derive(Drop)]` 这些 M1 一定会遇到的形式，rt2rs 目前遇到 `ghost` 的其他用法会直接拒绝，还没有实现。

## FEVM 上的 QEMU 与 OpenSBI

FEVM 没有安装 `qemu-system-riscv64`，只装了 x86 版 QEMU 10.2.1。apt 的候选版本是 `qemu-system-riscv 1:10.2.1+ds-1ubuntu3.4`，它依赖 Ubuntu 的 `opensbi 1.8.1-1` 包；Ubuntu 版的 `-bios default` 用的是这个包里的固件，而不是上游 QEMU 自带的固件。

为了看到真实的启动横幅，我只用 `apt-get download` 把这两个 deb 解到 `~/rattle-exp/debs/qemu`，没有安装任何系统包，然后运行 `qemu-system-riscv64 -L x/usr/share/qemu -machine virt -nographic -bios x/usr/lib/riscv64-linux-gnu/opensbi/generic/fw_dynamic.bin`。所需的共享库 FEVM 上都有，它能直接运行。横幅显示 `OpenSBI v1.8`，`Runtime SBI Version : 3.0`，`Standard SBI Extensions : ipi,pmu,srst,sse,hsm,rfnc,fwft,time,base,legacy,dbcn,dbtr`。所以设计要用的 BASE、TIME、SRST、DBCN 都在。据我所知，OpenSBI 从 v0.9 起支持 SRST，从 v1.3 起支持 DBCN（SBI 2.0），v1.8 两者都有，与横幅一致。

M1 起每个里程碑都要在 QEMU 上启动。是用这种解在用户目录下的 QEMU，还是由主人装系统包，需要主人决定。

## 预算读数（bca 2.6.0，SHA-256 固定）

代码 10,022 / 200,000；其他 4,695 / 20,000。计量口径写在 `scripts/budget.py` 开头：`.rs`、`.sh`、`.py` 用 bca 的 tokens；`.rt` 复制成 `.rs` 后用 bca（bca 的 Rust 解析器遇到合约语法会产生错误节点但不失败，仍按叶子计数，例如 `klog` 有 42 个错误节点）；Starlark 文件复制成 `.py` 后用 bca；`.antt` 和 bca 不认识的其他文件（TOML、YAML、`.bazelrc`、反例表等）用一个最小词法计数器（去掉注释后，字符串、词和其他单个字符各算一个）。`antt tokens` 需要先把文件完整求值，不适合当计数器。Markdown 文档不计入。rt2rs 生成的 `.rs` 不提交，因此不计入；作为对照，三个探针的 `.rt` 计 393、781、1,524，擦除后的 `.rs` 计 227、501、656。

| 类别 | 文件 | 读数 |
| --- | --- | --- |
| 代码：探针一 | `probes/klog/src/lib.rt` 393，`specs/Lib.antt` 281，`proofs/Invariants.antt` 204，`proofs/Lib.antt` 61 | 939 |
| 代码：探针二 | `probes/ktrap/src/lib.rt` 781，`specs/Lib.antt` 813，`proofs/Invariants.antt` 155，`proofs/Lib.antt` 61 | 1,810 |
| 代码：探针三 | `probes/sv39/src/lib.rt` 1,524，`specs/Lib.antt` 1,914，`proofs/Invariants.antt` 100，`proofs/Lib.antt` 259 | 3,797 |
| 代码：rt2rs 与胶水 | `tools/rt2rs/src/main.rs` 3,435，`os/src/lib.rs` 41 | 3,476 |
| 其他：工具链与预算 | `fetch-toolchain.sh` 510，`prefetch-bazel.py` 880，`budget.py` 1,439 | 2,829 |
| 其他：门禁与反例 | `mutants.sh` 267，`rt2rs-check.sh` 110，`mutants/*.tsv` 1,043，两个工作流 249 | 1,669 |
| 其他：构建配置 | `MODULE.bazel` 34，三个 `BUILD.bazel` 54，`.bazelrc` 29，`.bazelversion` 5，`.gitignore` 34，`budget.toml` 9，`Cargo.toml` 18，`Cargo.lock` 14 | 197 |

计数口径中的三点（`.rt` 复制成 `.rs`、生成物不计、rt2rs 用 Rust 计入代码）按 Conductor 的暂定做法执行，待主人确认。

## 汇编与胶水层

M0 没有写汇编、链接脚本或 ecall、CSR 胶水。手写的 Rust 胶水只有 `os/src/lib.rs`（`#![no_std]` 和三个模块声明），已可以交给独立审阅。

## 验收标准

主人 12-21 定的最终验收标准是：rt2rs 生成的 Rust 内核经 rustc 编译后，在 QEMU RISC-V（`qemu-system-riscv64 -machine virt`）上运行起来。M1 是第一个启动点，要跑通 ch4 的用户测例；之后每个里程碑都要保持内核能启动。M0 的范围只要求探针五生成的代码能编译到 `riscv64gc-unknown-none-elf`，这一点已经做到。

## 按实测重估 M1 到 M4

我看不到设计报告原文，下面按 Mermaid 设计图里的 M1 到 M4 估计，单位是代理墙钟，机器时间另计。M0 实测给了两个与预期不同的信号。第一，默认策略比预想的强：三个探针总共只写了三个循环不变式、一个手写目标和六条 specs 引理，带分配的 map、树不变式保持和五步组合都是自动的。第二，验证非常快，增量验证一两秒，一个反例构建两秒左右，所以证明的迭代成本主要在思考，不在机器。风险也随之看清：大函数可能碰到 AnTT 的步数上限，而 ch4 的真实代码比探针大一个数量级；另外每个里程碑都要启动 QEMU，调试启动问题的时间验证工具帮不上忙。

M1（ch4 全部转成 `.rt` 并启动）：3 到 5 天。主要工作是把六个外部依赖换成自己的代码（riscv 的 CSR 访问和 sbi-rt 进胶水层，buddy 分配器换成位图帧分配，bitflags 换成常量，xmas-elf 换成手写 ELF64 程序头解析，lazy_static 换成 Kernel 对象），内核不用堆所以 `Vec`、`BTreeMap` 都要改成定长数组，以及 trap 改成 run-to-completion、去掉 `__switch`。"内存安全自动证明"建议先用 `#![dialect(Rust)]`，这样溢出和越界是 panic 而不是证明目标。rt2rs 要补上多文件 crate、ghost 参数、`impl Model` 和 `#[derive(Drop)]`。还要写 entry.asm、trap.S、linker.ld、link_app 并交给独立审阅，并在 QEMU 上跑通 ch4 测例。Rattle 没有 `static mut`、`asm!`、`core::arch`、`include_bytes!`，这些都只能放在胶水层。M1 需要先确定 QEMU 的来源。

M2（页表）：1.5 到 2.5 天。M0 已经有 map、帧引理和树不变式。还要做 unmap，并按 12-21 的决定在中间表变空时立即回收；这需要"表为空"的判定、解链后被回收的帧不可达的证明，以及 `used` 与可达性之间的双向关系（M0 只要求"可达则已用"）。还要加入 U、R、W、X 权限位，拒绝大页，并把定长数组换成 HAL 的 `PageMemory` trait，trait 用 ghost 成员给出同一份 `List (List ℕ)` 模型。

M3（地址空间）：2 到 3 天。mmap、munmap、sbrk 的合约，地址空间之间的帧不相交（隔离性），以及用户缓冲区的逐页翻译与权限检查。unmap 立即回收中间表会让 munmap 的合约多一层"回收后其他映射不变"，好在 M0 的帧引理正好覆盖这种论证。

M4（任务与系统调用）：2 到 3 天。调度与分发的合约可以直接从探针二扩展；ELF 解析是有界字节解析，工作量中等；最后是补齐反例和与 QEMU 输出对照。

合计 8.5 到 13.5 天代理墙钟。预算方面，M0 用了代码的 5%、其他的 23%。ch4 内核约 3,000 到 4,000 行，换成 `.rt` 加合约，估计代码会用到 6 万到 10 万 token，在 20 万以内。"其他"更紧：汇编、链接脚本、QEMU 运行脚本和不断增加的反例表都计入这一项，反例每条约 40 个 token，500 条就是 2 万。反例表计入哪一项，建议 M1 前请主人确认。

## 仍待决定的事

需要主人决定的有四件：QEMU 的来源（用户目录下解出的 deb，或系统安装）；TRUST.md 里待确认的三条；预算计数的三点暂定口径；以及反例表计入"其他"预算是否合适。

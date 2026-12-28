# AGENTS.md

本仓库是主人的个人实验：用 Rattle 验证 rCore ch4，现在做到 ch5，加上 ch9 的 `sleep`、线程、锁、信号量、条件变量、死锁检测、描述符表、管道、`kill`、`sigprocmask`、键盘和鼠标的 `event_get` 以及显存的 `framebuffer` 和 `framebuffer_flush`，`exec` 可以带参数，串口输入由外部中断送来，网卡收到的 ARP 请求由内核应答，正在做 ch9 的磁盘和文件系统（现在能创建、写、截断、链接和删除文件，也有 `fstat`；读文件的线程睡着等磁盘的中断）。下面的规则适用于在这里工作的所有代理和人。

## 工作原则（主人 2026-12-21 定）

这是实验，不是生产项目。不考虑任何向前兼容：不留旧接口，不加可选字段或版本过渡，不写迁移代码，不保留被替代的实现或注释掉的代码。架构变化时，直接全盘修改受影响的代码、合约和文档，让仓库任何时刻都只反映当前设计。删掉的旧代码不占预算。

## 源码与生成物

`.rt`（Rattle 的 Rust 方言加合约）是唯一源码。`kernel/` 是内核的 Rattle crate，`fs/` 是它用到的文件系统的 crate，后者不认识内核，只通过 `BlockDevice` 使用磁盘。`tools/rt2rs` 擦除合约和 ghost，生成部署用的 `.rs`；生成物放在 `target/gen`，不提交、不手改。跳板的汇编也是生成物：`tools/trampoline-asm` 由 `kernel/src/trampoline.rt` 的指令表打印，`scripts/check-trampoline.py` 把最终映像与表逐条核对。只有平台垫片 `os/src`（其余汇编、链接脚本、SBI 与 CSR 胶水、HAL 的实现、陷入路径）手写，它们属于 `TRUST.md` 的第四条，登记在那里的胶水登记表中，改动后交给独立审阅。

内核模块分两种方言。`fmt`、`sched`、`sync`、`deadlock`、`thread`、`process`、`signal`、`files`、`frame`、`page_table`、`packet`、`pipe`、`keys`、`space`、`store` 用普通 Rattle，溢出和越界都是证明目标；其余模块在文件开头写 `#![dialect(Rust)]`，溢出和越界在运行时 panic，内存安全自动证明，它们同样可以带合约（`elf`、`loader`、`syscall`、`disk`、`blocks`、`queue`、`net`、`screen`、`kernel` 都带）。`fs` 里只有挂载镜像的 `check` 用 Rust 方言，它只在启动时运行；写到一半停机会留下改了一半的盘，所以改盘的代码都用普通 Rattle。生成的代码因此用 `-C overflow-checks=on` 编译。

规格只有一份：合约用到的 AnTT 定义写在 `kernel/specs/` 里（分页、帧分配器和 HAL 的内存模型在 `Paging.antt`，地址空间和用户内存的内容在 `Space.antt`，两个空间之间的复制在 `Copy.antt`，空闲帧和已映射页在 `Count.antt`，`fork`、`exec`、`spawn` 的结果和失败原因在 `Perform.antt`，`exec` 读参数、往新栈上放参数时用到的引理在 `Args.antt`，分配器的账目在 `Account.antt`，调度在 `Stride.antt`，锁、信号量、条件变量和线程在等什么在 `Waiting.antt`，什么样的等待算等死在 `Deadlock.antt`，线程的编号、退出码和寄存器在 `Thread.antt`，进程树在 `Process.antt`，各任务之间的隔离不变式在 `Isolation.antt`，系统调用的返回值在 `Syscall.antt`，定时器、控制台和 PLIC 在 `Console.antt`，外部中断做什么、内核留着的串口字节、读标准输入和等磁盘在 `Devices.antt`，描述符表在 `Files.antt`，管道的读写、等待和叫醒在 `Pipe.antt`，哪些信号待处理、哪些被屏蔽、哪个信号结束哪个进程和退出码是什么在 `Signal.antt`，打开、读、写、链接和删除文件的系统调用、`fstat` 以及内核文件部分保持什么在 `Store.antt`，virtio 块设备的模型在 `Virtio.antt`，磁盘驱动保持什么、哪些块在来的路上在 `Blocks.antt`，键盘、鼠标和显示设备的模型在 `Queue.antt`，前两个的驱动保持什么、`event_get` 返回什么在 `Input.antt`，显示设备的驱动保持什么、显存怎样映射、`framebuffer_flush` 做什么在 `Screen.antt`，网卡的模型在 `Wire.antt`，它的驱动保持什么、一次中断收哪些帧、发什么在 `Card.antt`，收下哪些帧、怎样应答在 `Net.antt`，ELF 的字段在 `Elf.antt`，跳板用到的 CPU 模型在 `Cpu.antt`，跳板的定理在 `Trampoline.antt`，模型能识别的错误在 `Mistakes.antt`；块缓存、位图和字段在 `fs/specs/Lib.antt`，文件的块在 `fs/specs/Volume.antt`，目录、文件内容和整个镜像的不变式在 `fs/specs/Store.antt`，挂载时的检查在 `fs/specs/Check.antt`，取一块和还一块在 `fs/specs/Tree.antt`，改盘的调用做什么在 `fs/specs/Write.antt`，计数在 `fs/specs/Count.antt`），引理也陈述在这同一组定义上。不另建可能与代码漂移的独立模型。`sail/` 是建在内核 crate 之上的两个 crate，没有自己的模型：`sail/step` 证明在两张指令表用到的范围内，`Cpu.antt` 的一步也是 Sail 的 RISC-V 模型的一步，`sail/whole` 证明内核的两张指令表在 Sail 的模型上从头跑到尾。内核不依赖它们。给指令表加新的指令或 CSR 时，这两个 crate 要跟着改，否则它们的构建失败。页表的每一步是一次写入，它的引理在 `Paging.antt` 里，`proofs/Lib.antt` 只把引理套到代码上。跨多次陷入的定理在 `proofs/Rounds.antt`，它引用生成的合约，而 `specs/` 在合约之前检查，所以只能放在 `proofs/`。

## 可信边界

见 `TRUST.md`。每条公理（Rattle 的 `requires` 中由垫片保证的前提、AnTT 中的 `axiom`、HAL 合约）都要注明它属于 `TRUST.md` 的哪一条。

## 预算

`budget.toml` 记录主人定的两个上限，CI 的 `budget` 工作流按它门禁，计量方法写在 `scripts/budget.py` 的开头。只有主人改上限。读数接近或超过上限时停下来报告读数，不要继续，也不要用其他办法让门禁通过。不得用压缩写法、合并无关代码、删类型注解、把逻辑挪进字符串或不计数的文件类型之类的手段压低读数。

## 工具链与验证

工具链固定上游 `anthropics/rattle@3237c1496`，用社区构建 `suryarajendhran/rattle-builds` 的 `rattle-3237c1496`，不自举、不自编译 rattle 或 AnTT。

1. `scripts/fetch-toolchain.sh download DIR`、`source DIR`、`install DIR` 下载、校验并安装二进制和预验证标准库（`checked.tar.gz`）。
2. `python3 -I scripts/prefetch-bazel.py DIR/upstream/rattle CACHE` 按上游锁定的哈希准备 Bazel 的下载缓存，网络慢的机器可以整体拷过去。
3. 把 `third_party/rattle` 链到 `DIR/upstream/rattle`，在 `user.bazelrc` 里写本机的 `--repository_cache`、`--repo_env=CC=...` 和并行度（这两个路径都在 `.gitignore` 里）。
4. `bazel build //kernel` 验证内核和它用到的 `fs`，构建通过即证明通过；`.bazelrc` 固定了 `--define checked=take`，它只采信 Rattle 自己的逻辑和标准库的证明，这两个 crate 的证明每次都检查。CI 的 `proof` 工作流在每个 PR 和 main 上做同样的事。`python3 -I scripts/mutants.py` 先做同样的证明，再套用 `mutants/*.tsv` 里的每个反例，只检查反例所在的那个 crate，每个都必须验证失败，并且失败的目标里要有这一行写明的那个，少一条就不通过。反例各用一份预热好的 AnTT 缓存的副本，正式证明不用这份缓存；`--cold` 让每个反例从空缓存开始，换工具链时跑一遍，与平时的结果（`target/mutants.tsv`）对照；每次运行都先删掉这个文件，所以运行之前要把平时的结果另存一份。CI 的 `mutants` 工作流在 main 的 push 和手动触发时跑全表，用 `--part 1/10` 到 `--part 10/10` 分给十台机器，另一台机器同时对同一个提交运行 `bazel build //kernel`，十一个任务都通过才算通过。那十台用 `--proof-elsewhere`，不重复做正式证明，只确认没有改动的源码能通过检查反例的那条命令；本地跑表不加这个选项。只改根目录的 `.md` 或 `docs/` 的 push 不跑，新的运行会取消同一分支上还没跑完的旧运行。它不在 PR 上跑，所以改动合约、证明或反例的 PR 要自己先跑一遍。
5. `bazel build //sail/whole:sail_whole` 验证 `sail/` 的两层，连同内核。Sail 的模型和关于它的定理是从 Lean 翻译来的，`MODULE.bazel` 按 SHA-256 从 `rcore-rattle-sail` 的发布附件取；取不到或哈希不符就失败。检查译文约一分钟（12 核），只在译文或工具链变了时才重做；其余部分在它们的输入变了时重证。CI 的 `sail` 工作流在每个 PR 和 main 上都构建这个目标，由 Bazel 按哈希决定要不要重证；main 留下的 Bazel 缓存只用来省时间，PR 只读，每周从头证一次。`python3 -I scripts/mutants.py --target //sail/whole:sail_whole sail/mutants.tsv` 检查只有 Sail 能发现的反例，它直接改当前检出的文件，每条之后还原；被 SIGKILL 结束时来不及还原，之后用 `git diff` 检查。CI 只在 main 上跑这张表，所以改动 `kernel/specs/`、指令表或 `sail/` 的 PR 要自己先跑一遍。
6. `scripts/rt2rs-check.sh` 擦除、做往返检查并把 `fs` 和 `kernel` 编到 `riscv64gc-unknown-none-elf`，再在宿主机上运行 `tools/frames`：它让擦除后的 `net` 和 `packet` 面对一个假的网卡，给出 QEMU 不会给的长度和收不完的帧。
7. `scripts/run-qemu.sh WORKDIR` 按固定提交号取参考测例和检查器、离线构建测例（需要 `nightly-2024-05-02` 和 riscv 目标）、构建内核映像，在系统的 `qemu-system-riscv64 -machine virt -bios default` 上启动，再核对串口输出。检查器的 ch5b、ch5、ch6b 和 ch6 用不同的初始进程，所以各启动一次，各用对应的模式。程序是磁盘上 easy-fs 镜像里的文件，内核从那里装载；`scripts/build-image.sh` 用固定提交号的检查器打包程序和官方 `easy-fs` 打包镜像，换初始进程只换镜像。在这之前它用真正的初始进程 `ch7b_initproc` 启动一次，它的 shell 是 `ch7b_user_shell`；再用 `ch8b_user_shell` 启动一次。由 `scripts/shell.py` 向两个 shell 输入带参数和不带参数的命令并核对输出，两份命令里都有重定向，后一份里还有管道；它也按 `tests/keys.rs` 的提示向这个测例输入字节；再各启动一次没有磁盘的、读盘出错的和镜像损坏的（`scripts/bad-images.py`，每种坏法一次）机器，内核都要报告后关机。程序只读盘的启动各用一张重新打包的盘，其中一次写保护，启动后核对盘上的内容没有变。`tests/stuck.rs` 在全体等死之前改写一个文件的开头，关机后盘上只能有这一处改变；在同一张盘上再启动两次，那时它还开着一个已删除的文件，第三次启动归还之后又建同样的一个，两次之后的盘逐字节相同。检查器的 ch6b 和 ch6、`ch6_file3`、`tests/writes.rs` 和 `tests/links.rs` 写文件，各在一张新盘上启动，再在留下的盘上启动一次，内核重新检查整张盘；`ch6_file3` 每次启动后，根目录以外占用的块数与开始时相同，第二次之后根目录的大小与第一次之后相同；`tests/links.rs` 第一次结束时还有进程开着一个已删除的文件，第二次启动时内核要把它的块归还；`tests/writes.rs` 还在写保护的盘上启动一次，内核要报告后停机。检查器的 ch8b 和 ch8 也这样启动两次。这四个测例每次启动后还核对：没有 panic，启动的程序数与退出码的个数相等，退出码除 `run-qemu.sh` 里写明的三个程序外都是 0。`tests/processes.rs` 同时有满 128 个进程和 64 个别的线程，也在同一张盘上启动两次，每次之后占用的块数与开始时相同；`tests/signals.rs` 也是，它的初始进程最后因为解除屏蔽而结束。`ch5b_forktest`、`ch7b_pipetest`、`ch8b_race_adder_atomic` 和 `ch7b_run_pipe_test` 各作一次初始进程，单独核对输出。参考测例没有覆盖的调用由 `tests/` 里自写的测例检查，它们与参考测例一起构建：`sleep.rs`、`threads.rs`、`early_exit.rs`、`barrier.rs`、`args.rs`、`locks.rs`、`deadlock.rs`、`stuck.rs`、`writes.rs`、`links.rs`、`pipes.rs`、`crossed.rs`、`kill.rs`、`signals.rs`、`processes.rs`、`keys.rs`、`input.rs`、`screen.rs`、`arp.rs` 各作初始进程，`descriptors.rs`、`files.rs`、`cmdline_args.rs`、`capitals.rs`、`until_timeout.rs` 和它要结束的 `infloop.rs` 由 `scripts/shell.py` 在 shell 里运行。`reads.rs` 启动两次，由 `scripts/reads.py` 用 QMP 控制：一次让磁盘变慢，看读文件的进程等磁盘时计算的进程是否照常前进，另一个进程画图时画面和读到的内容是否都对，再让几个进程同时读、写、退出和装载程序；一次在留下的盘上让两个块读不出来。`input.rs` 启动五次：有键盘和鼠标、只有键盘、只有鼠标、两个都没有、键盘的槽里是别的设备；`scripts/input.py` 用 QMP 按键、移动鼠标，再让它看指定的次数，核对次序和数值。`screen.rs` 启动四次：有显示设备、没有、它的槽里是别的设备、它的内存不够；`scripts/screen.py` 让它画图，每一步之后用 QMP 截屏，逐像素核对。`arp.rs` 启动三次：有网卡、没有、它的槽里是别的设备；`scripts/net.py` 在网线的另一头发 ARP 请求和各种残缺的帧，在程序计算、睡着和全体等待时核对每个应答的字节，以及不该应答的都没有应答。除了 `reads.rs` 限速的一次有显示设备，其余各次启动都不加这四个设备。CI 的 `qemu` 工作流做同样的事。

仓库将来公开：不放密钥、本机绝对路径、主机名或 IP、账号信息，也不提交社区构建的二进制。

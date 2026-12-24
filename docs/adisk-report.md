# 异步磁盘报告

日期 2026-12-25。线程读文件时，第一段要的块不在缓存里，内核就向磁盘发出请求，让线程睡着等；磁盘完成后发中断，内核把块收下，叫醒它，它从头执行同一次读。等的时候别的线程照常运行。以前内核自己一直看磁盘，直到块读回来，这期间谁也不能运行。读的其余各段，以及打开、写、链接、删除、`fstat`、`exec`、`spawn` 和启动，仍然由内核自己看着磁盘等（下面叫轮询）。

## 做了什么

| 部分 | 内容 |
| --- | --- |
| `kernel/src/disk.rt` | 驱动多四条线。第 s 号槽（1 到 4）的请求对应第 s − 1 条线，数据进第 s 个缓冲区；线上记着块号，以及它在路上、已经读来、还是被磁盘拒绝。`fetch` 不等待：块已读来就交给调用者，没有就发出请求；`collect` 收回磁盘做完的全部请求；`forget` 在写一块之前清掉它的线，在路上的先等它读来；0 号槽留给 `transfer`，它仍然轮询，等的时候收到别人的请求就记到线上 |
| `fs/src/ahead.rt` | `lacks` 说一次读的第一段还缺哪一块：inode，或通往数据的表，或数据；`adopt` 把读来的块放进缓存 |
| `kernel/src/store.rt` | `prepare`：缺的块发出请求，返回要等哪一块；读来的放进缓存，再看还缺不缺 |
| `kernel/src/syscall.rt` | 读文件先 `prepare`，要等就以 `Wait::Sector` 睡着，寄存器和 `pc` 不变 |
| `kernel/src/sync.rt` | 等待多一种 `Sector`：它不在路上了，就叫醒 |
| `kernel/src/kernel.rt` | `boot` 让 PLIC 也通知 8 号源；`serve` 认领到 8 号时先应答磁盘，再收取，最后完成中断 |
| `kernel/src/hal.rt`、`os/src/platform.rs` | 新方法 `disk_ack`；`used` 记下看过几次；`heed` 只在通知串口时写串口的寄存器 |

线只有四条。都在路上时，第五个读者轮询。线上读来的块一直没有人取，在线用完时会被让出，要它的线程重新请求。让出的总是编号最大的一条，所以读者比线多时，其余几条上的读者等得到自己的块。

## 合约说什么

| 函数或子句 | 结论 |
| --- | --- |
| 两次调用之间（`Driven`） | 在路上的都是读，每个对应一条线，块号和缓冲区与线上记的相同；已经读来的线，缓冲区里就是那个扇区现在的内容；0 号槽空着 |
| `fetch` | 答“在这里”时，交出的就是扇区的内容；答“在路上”时，请求确实发出去了，或早已发出；只有磁盘拒绝过这一块，或四条线都在路上而且都是别的块，才让调用者自己去读。别的线程等着的块仍在路上 |
| `transfer` | 返回的是自己那个请求的结果，记下的拒绝也只是自己的；写的扇区不能还在线上 |
| `collect` | 收到 used 环里没有新的为止 |
| 读文件（`trap` 的 `reads`，`Fetches`） | 要等时：长度至少是 1，用户内存可写，描述符是可以读的文件；等的那一块是这次读首先需要的，缓存里没有，而且在路上；内存、描述符表、磁盘的内容都没有变。否则与以前一样，读到多少、内容是什么、什么时候可以失败，都没有放宽 |
| `fs::store::read` 的 `hit` | 这次读的第一段要的块都在缓存里时，设备和缓存都不变，所以被叫醒之后块已在缓存里的读不再等磁盘。经 `cache::load`、`cache::read`、`half::read`、`field`、`block` 逐级说出 |
| `trap` 的 `files` | 读文件要么照 `Filing` 做完，要么照 `Fetches` 开始等，没有第三种 |
| `interrupt` 的 `serves` | 认领到磁盘时：先应答，记下那时看过几次；之后至少再看一次，直到没有新的；每条在路上的线要么不变，要么变成读来或被拒绝；完成中断 |
| `trap`、`interrupt`（`Awake`） | 返回时，还在等的每一块都在路上 |
| `Wait` 和 `Stuck`（`Hopes`） | 有线程在等磁盘时，内核等中断，不报告全体等死 |

`Rounds.antt` 里新的结论，说的都是陷入、中断和空闲的任意混合：

| 定理 | 内容 |
| --- | --- |
| `step_awake` | 每次陷入之后没有人在等已经到了的块；陷入没有留下请求（`exec`、`spawn`、`fork`、`framebuffer`），或者没有线程可运行时，`reap` 之后仍然如此 |
| `block_wakes` | 一次中断之后，原来等某一块的线程要么还在等，而且那一块还在路上，要么已经就绪 |
| `Quieted` 多 `Awake` | 内核空闲时，等磁盘的线程等的都是在路上的块，所以会有中断来叫醒它 |
| `made_again` 推广 | 发出调用的可以是读文件：醒来之后从原处重新执行同一次读 |
| `waiting_open` 推广 | 开始等磁盘的读，它的结局满足 `trap` 的全部子句 |

等的线程至多晚多久醒：`exec` 和 `spawn` 读程序时轮询，可能收下别人等的块，而 `reap` 不改等待表。这时马上要运行一个线程，下一次陷入或中断叫醒那个等着的，最迟是时钟陷入，即一个时间片。空闲时不会这样，由 `step_awake` 和 `Quieted` 说明。

## 哪种情形由什么管

设计写在链接、删除、管道、`kill`、键盘和鼠标合入之前。下面是合入之后要重新核对的情形。

| 情形 | 会怎样 | 由哪条合约管，用什么检查 |
| --- | --- | --- |
| 在等的块被删除、清空、截断，块又分给别的文件 | 内核写这一块之前先 `forget`，在路上的等它读来，线清掉。等的线程醒来从头读，看到的是新的长度和新的块 | `transfer` 的前提 `Unlined`，`forget` 的 `driven`，读完时的 `ReadsFile`；反例“写之前不问线”“不等在路上的读就写”“不清线”；`tests/reads.rs` 的 `cut` |
| 同一块既在路上又被写 | 同上；而且任何两个在途请求都不会一个写、另一个读同一个扇区 | `Offered` 的 `Alone`；`tests/reads.rs` 的 `mixed`：读到的每一块都完整，不早于读开始之前已经写完的那一版 |
| 描述符被同一进程的另一个线程关掉 | 醒来重新执行，返回 −1 | `Fetches` 只说等的时候，读完或失败由 `Filing`；`shut` |
| 最后一个描述符关闭，无名文件要释放 | 释放时的写都经 `write_block`，所以同样先 `forget` | `close`、`vacate` 的 `Stored`；`tests/links.rs` 的各次启动 |
| 等着的线程的进程被 `kill`，或随主线程退出 | 它不再等。它的线留着，块来了可以被别人用，或在线用完时让出 | `Ended`，`room` 的 `some`；`gone` 连着结束 12 个这样的进程，再让 5 个进程同时读 |
| 线程单独退出 | 它自己不可能在等。退出这次陷入的末尾照样叫醒别的等到了的线程 | `trap` 的 `sync` 对 93 号的一句；两条反例，一条不叫醒，一条叫醒了块还没到的 |
| `exec` 期间别人的块到了 | 见上一节 | `step_awake`；`programs` |
| 别人的请求出错 | 记在那条线上，不算进 `transfer` 的结果，也不算进这次调用的拒绝 | `refused` 按槽分开记，`transfer` 的 `refused`；`errors` |

## 改动的合约

基准是 `ec37121`，即合入外部中断之后的 main。下表由逐个比较两个提交的声明得出，HAL 和跨陷入的定理另外逐条比较。没有列出的，文字都没有改。

| 声明 | 改动 |
| --- | --- |
| HAL 的 `used` | 多记一次看过（`asked`） |
| HAL 的 `heed` | 前提从只能是 10 号变成 8 号或 10 号 |
| HAL 的 `disk_ack` | 新方法，记下 `Acked`（A51） |
| `Disk` | 多 `asked`；`refused` 从一个列表变成每个槽一个 |
| `Driven`、`resting`、`Driver` | 从“没有请求在途”变成“在途的都是读，与线相符”。引用它的合约文字不变，意思随它改变，见下一节 |
| `Refusal`、各处的 `refused` | 说的是 0 号槽，即内核自己等的那些请求。读失败、打开失败等的理由因此仍然是自己的请求被拒绝 |
| `transfer`、`submit`、`finish`、`claimed` | 允许别的读在途；`claimed` 的反方向写全，所以 `submit` 不能无故拒绝 |
| `Attends`、`serve`、`Serves` | 听 8 号和 10 号，别的都没有开；多磁盘的一支 |
| `boot` 的 `dev` | 多一次 `heeding … 8` |
| `trap` 的 `files` | 系统调用的一句变成两支：`Filing`，或者读文件开始等（`Fetches`） |
| `trap` 的 `reads`、`Reading` | 多一个参数，说读文件开始等时等的是什么。读文件的一支原来说读文件从不等（`got ≢ Parks`），现在说可以等，等的时候满足 `Fetches`。单看这一条，它变弱了 |
| `trap` 的 `awake` | 新子句 |
| `trap` 的 `sync`、`fate` | 时钟、锁一类的调用、线程单独退出，末尾都多一次 `Stirred`：条件已经成立的等待者被叫醒。前两处在设计里，第三处见“与设计的差别” |
| `interrupt`、`poll` 的 `procs` | `interrupt` 多 `Awake`；`poll` 多一句：原来 `Awake`，之后仍然 `Awake` |
| `Ripe`、`Known`、`Own`、`Queued`、`Repeats`、`Hopeful`、`Shut`、`Woken` | 多 `Sector` 一种，与等串口的同样对待 |
| `Parked` | “等着的都确实要等”对等磁盘的不再要求（`OnDisk`），它们由 `Awake` 说。原因是 `reap` 可能收下别人等的块 |
| `dispatch`、`read` | 与 `trap` 的改动对应 |
| `fs` 的 `cache::load`、`cache::read`、`half::read`、`store::field`、`store::block`、`store::read` | 各多一句 `hit` |
| `Kept`（`Rounds.antt`） | 中断对磁盘的影响从“状态不变”变成：驱动和磁盘都不变，或者照 `Collects`：扇区的内容和大小不变，内核自己的请求没有新的拒绝，只有在路上的线变成读来或被拒绝，至少看过一次，而且没有剩下的 |
| `interrupt_open`、`filing_open`、`hearing_open`、`killing_open`、`waiting_open` | 多前提 `Awake`。`flushing_open` 也多这个前提，见“与显存合在一起” |
| `waiting_open`、`made_again` | 推广到读文件；`made_again` 的陈述通过 `Halting` 改变 |

`TRUST.md` 新增 A50 到 A52，改 A3、A4、A32、A34、A35。A50 引的 QEMU v10.2.1 源码（`include/hw/riscv/virt.h`、`hw/riscv/virt.c`、`hw/virtio/virtio-mmio.c`）、A51 引的 virtio 1.2 各节和表 4.2，以及 PLIC 规范 1.0.0 的两节，都逐条对过原文。A51 把规范说的和 QEMU 实测的分开写：两个中断寄存器和通知的机制在 legacy 接口下不变，是规范 4.2.4 说的；先应答后收取可以用，依据是 QEMU 的源码和启动。

### 文字不变而意思变了的

`Driven` 是 `Mounted` 的一部分，`Mounted` 是 `Stored` 的一部分。下面各处的前提和结论引用它们，文字没有改，允许的状态多了“有读在途”：

| 引用 | 在哪里 |
| --- | --- |
| `Driven` | `blocks.rt` 的 `start` 和 `BlockDevice` 的 `ready`，所以也包括 `fs` 里全部以 `ready` 为前提和结论的函数 |
| `Mounted` | `store.rt` 的 `start`、`find`、`load`、`length_of`、`fetch`、`names_of`、`create`、`add_name`、`drop_name`、`clear`、`free`、`release`、`stretch`、`put`、`piece`，`kernel.rt` 的 `named` |
| `Stored` | `store.rt` 的 `open`、`read`、`write`、`close`、`vacate`、`link`、`unlink`、`stat`，`syscall.rt` 的 `dispatch`、`read`、`write`、`pipe`，`kernel.rt` 的 `boot`、`trap`、`reap`、`interrupt`、`perform`、`fork`、`exec`、`spawn`、`end_process` |
| `Stored`，跨陷入的定理 | `Rests`、`Quieted`、`step_rests`、`poll_rests`、`after_stored`、`filing_open`、`killing_open` |

## 与显存合在一起

磁盘的一边是 `bf246fe`，显存的一边是 `7dccc44`，共同祖先是 `ec37121`；之后又合入显存的 `c6e9f03`，它与 `7dccc44` 相比只改了文档、注释，并加了两条反例，下面的比较结果不变。把 `specs/` 的声明、`src/` 的合约和类型、`Rounds.antt` 的声明，按共同祖先、两边和合并结果四份逐个比较，合并后共 3,805 项。只由一边改过的 456 项里，454 项与那一边的文字相同。另外两项是显存一边新加的 `flushing_open` 和它不公开的引理 `queues_open`，都多了前提 `Awake`。

| `flushing_open` | 陈述 |
| --- | --- |
| 改前（`7dccc44`） | … `→ Painted q' (screen_at k.frames.base) (I.dev h') → TrapNeeds (both k k) (both h h) (both ctx ctx) UserEcall stval → let k1 …` |
| 改后 | … `→ Painted q' (screen_at k.frames.base) (I.dev h') → TrapNeeds (both k k) (both h h) (both ctx ctx) UserEcall stval → Awake k.store k.sync.wait → let k1 …` |

它说 `trap` 的各子句对 2001 号可以同时满足。磁盘的一边让 `trap` 多保证 `awake`，所以结论变强；`trap` 的前提里没有 `Awake`，这一项只能从陷入开始时的 `Awake` 得出。原因与另外四条 `_open` 相同，没有说到的那一种陷入也相同，见“合约没有说的”。

两边都改过的有四项：

| 声明 | 共同祖先 | 磁盘的一边 | 显存的一边 | 合并 |
| --- | --- | --- | --- | --- |
| `boot` 的 `dev` | `LogsBeside (heeding (dev h.old) 10) io`；`record io { queues = … }` | `LogsBeside (heeding (heeding (dev h.old) 10) 8) io` | `record io { queues = …; panel = … }` | 两处都改 |
| `Kept`（`Rounds.antt`） | `queues` 说内核的记录和三个设备的队列不变；`disk : (I.dev h').disk ≡ (I.dev h).disk` | `disk` 改成：驱动和磁盘都不变，或者照 `Collects`；多 `cache : k'.store.cache ≡ k.store.cache` | `queues` 多 `(I.dev h').panel ≡ (I.dev h).panel` | 三处都有：画面不变，缓存不变，磁盘不变或者照 `Collects` |
| `hearing_open`（`Rounds.antt`） | 没有下面两个前提 | 多 `Awake k.store k.sync.wait` | 多 `(q'.linked ≡ k.store.queues.linked) × (q'.turn ≡ k.store.queues.turn)` | 两个前提都有 |
| `serves_queues`（`Devices.antt`） | 结论是 `(s'.queues ≡ s.queues) × (new.queues ≡ old.queues)` | 陈述不变，证明多磁盘的一支 | 结论多 `(new.panel ≡ old.panel)` | 结论是显存一边的，对磁盘的一支也成立 |

有几处文字只由一边改过，意思随另一边改变。`Io` 多了 `panel`，而 HAL 的 `used`、`used_elem`、`disk_ack` 写的是“除 `disk` 和记录外与原来相同”，所以它们现在也说画面和三个设备的队列不变；`post` 和 `done` 写的是除那个设备的队列和画面外与原来相同，所以不改磁盘。`trap`、`reap` 和 `dispatch` 引用的 `Attends` 现在说开着的是 8 号和 10 号，`Stored` 允许有读在途，见上文。

合并才有的结论：

| 结论 | 在哪里 |
| --- | --- |
| 磁盘的中断不改画面，也不改内核对显示设备的记录 | `interrupt` 的 `queues`，由 `serves_queues` 从 `Serves` 的磁盘一支推出；跨陷入时是 `Kept` |
| 有磁盘的中断夹在中间时，没有 2001 号画面就不变，显存的内容也只会被看得见它的进程改 | `after_display`、`after_screen`，它们的中断一步现在包括磁盘的中断 |
| `framebuffer_flush` 轮询显示设备时不看磁盘，也不认领中断。这时磁盘做完的请求留着，回到用户态之后由中断收下；返回时还在等的每一块都在路上 | `trap` 的 `flushes`（`OnDisplay`）、`served` 和 `awake` |
| `framebuffer` 在 `reap` 里完成，设备都不变，所以不会收下别人等的块 | `reap` 的 `dev`、`perform` 的 `dev`。`step_awake` 的第二句只说没有请求的陷入，没有单独说它 |
| `boot` 启动显示设备，并让 PLIC 通知 8 号和 10 号，不通知显示设备的 7 号 | `boot` 的 `display`、`dev` 和 `served` |

显示设备一直不应答时，`framebuffer_flush` 不返回，等磁盘的线程也一直等着。规范没有规定显示设备多久应答（A41）。

反例加了 8 条，在 `mutants/reads.tsv` 的末尾，都在写明的目标上失败：

| 反例 | 守着它的 | 证据 |
| --- | --- | --- |
| 磁盘的中断顺带刷新画面 | `serve` 的 `serves` | 运行 |
| `framebuffer_flush` 等显示设备时收下做完的读 | `dispatch` 的 `flushes` | 运行 |
| `framebuffer_flush` 之后收下做完的读，不叫醒等它们的线程 | `trap` 的 `awake` | 运行 |
| `framebuffer_flush` 认领一个中断，没有人处理 | `dispatch` 的 `served` | 运行 |
| `framebuffer` 收下做完的读，这时已经过了叫醒的一步 | `perform` 的 `dev` | 运行 |
| `Serves` 的磁盘一支允许画面改变 | `serves_queues` | 成对的引理 |
| `used_elem` 的合约允许画面改变 | `finish` 的 `dev` | 引理：允许的结局里画面变了 |
| `done` 的合约允许磁盘改变 | `take` 的 `looks` | 引理：允许的结局里磁盘变了 |

“运行”是把擦除后的代码编到宿主机上，接模拟的磁盘、PLIC 和显示设备，用 24 个种子各跑一次：没有改过的代码都通过，这五条在每个种子里都报出不符。目标都是某一句合约；去掉那一句之后，目标不再失败。它们也是一次性的核对。

已有的反例等价地守着的，没有重复加：每次外部中断都刷新画面，或者使内核从此不用显示设备（`screen.tsv`，`interrupt` 的 `queues`）；`interrupt` 的合约不说画面不变（`screen.tsv`，`kept`）；`boot` 不让 PLIC 通知磁盘，或者改为通知 7 号（`reads.tsv`）；一次陷入的末尾不叫醒（`reads.tsv`，`trap` 的 `awake`）。

`tests/reads.rs` 多一步 `draws`，见“运行”。

## 与设计的差别

| 设计 | 这里 | 原因 |
| --- | --- | --- |
| 等待表 64 项，按任务 | 128 项，按线程；描述符和内存按进程 | 线程已经合入 |
| 没有说 93 号由非主线程调用时的 `sync` | 从 `Abandoned 512 旧 新` 变成先 `Abandoned`，再 `Stirred` | 叫醒发生在每次陷入的末尾，这一次也不例外 |
| `Parked` 对所有等待都成立 | 等磁盘的除外 | `reap` 收下别人的块之后，下一次陷入之前它不成立 |
| `filing_open` 多一个前提 | 另外五条 `_open` 也多同一个 | 见“合约没有说的” |
| 没有 `step_awake`、`block_wakes` | 加上 | 说明晚醒的上限，以及中断确实叫醒了等到的线程 |

## 与 rCore ch9 的差别

参考内核是 rCore-Tutorial-v3 的提交 `209476f2`，读的是 `os/src/drivers/block/virtio_blk.rs`、`os/src/main.rs`、`os/src/boards/qemu.rs`、`os/src/syscall/fs.rs`、`os/src/fs/inode.rs`、`easy-fs/src/vfs.rs` 和 `easy-fs/src/block_cache.rs`，没有运行。`TRUST.md` 的描述符与文件一条登记了同样的内容。

| 情形 | 参考内核 | 这里 |
| --- | --- | --- |
| 哪些操作等磁盘的中断 | 运行任务之前打开非阻塞方式（`rust_main` 里的 `DEV_NON_BLOCKING_ACCESS`），此后每读一块、写一块，当前任务都在条件变量上睡着，等 8 号中断叫醒 | 只有读文件的第一段等中断。读的其余各段，以及打开、写、链接、删除、关闭、`fstat`、`exec`、`spawn`，都由内核自己看着磁盘等 |
| 磁盘拒绝读或写一块 | 断言不成立，panic | 等中断的那次读被拒绝时，内核自己再读一次，这次成功就照常返回；再被拒绝，或者内核自己看着磁盘等的读被拒绝，就返回 −1 或已经读到的字节数，不再试。写被拒绝时内核报告后停机 |
| 读在等磁盘时，别的线程关掉或换掉这个描述符 | 不受影响：`sys_read` 等待之前已经复制了文件的 `Arc` | 醒来从头执行，重新查描述符：返回 −1，或者改读新的对象。等标准输入的读也是这样 |
| 读在等磁盘时，文件被清空或改写 | `Inode::read_at` 睡着时拿着整个文件系统的锁，所以别的线程这时改不了文件 | 醒来从头执行，读到的是醒来时的内容 |

## 合约没有说的

- 读文件一律轮询也满足合约。由 `tests/reads.rs` 在限速的盘上检查。
- 中断和请求最终会来、等的线程最终会运行，都没有陈述。
- `filing_open`、`hearing_open`、`flushing_open`、`waiting_open`、`killing_open` 说，合约允许的结局确实存在。它们从 `Awake` 出发，所以没有说到一种陷入：`exec` 或 `spawn` 收下了别的线程等的块之后的第一次。`trap` 的合约对这次陷入照样成立，没有证明的只是各子句在这时可以同时满足。
- 很多线程抢缓存时，一个读者可能多等几次：它的块放进缓存以后，要有 16 个别的块进来才会被挤掉。合约没有给次数的上限：每次都把等到的那块挤出缓存，再重新请求它，这样的实现也满足合约，它的读永远不会完成。
- 磁盘出错时，改磁盘的调用照旧停机，读返回 −1。一块第一次读出错时，内核再读一次，还出错才返回 −1。断电之后盘上是什么没有陈述。

## 反例

`mutants/reads.tsv` 有 65 条，其中 8 条见“与显存合在一起”。其余 57 条里 52 条改代码，5 条改弱定义。`kernel.tsv` 有 11 条、`devices.tsv` 有 2 条、`fs.tsv` 有 1 条照新的代码重写了替换式，坏处和目标都没有改；`kernel.tsv` 还有 1 条只改了目标的名字。与显存合起来之后，全表 1,224 条在提交 `a812ed7` 上全部运行过，分六份先后跑，8 个核、同时四条，一共 4,299 秒，每一条都在写明的目标上失败；`sail/mutants.tsv` 的 8 条也是。

改代码的 52 条除了证明失败，还有违反合约的直接证据。这一节里宿主机上的随机运行、去掉合约句子的核对和成对的引理都是一次性的核对，程序和引理不在仓库里，读者不能重跑；仓库里能重跑的是反例表、`tests/` 和 `scripts/`。50 条把擦除后的 `fs` 和 `kernel` 编到宿主机上，接一个模拟的磁盘和 PLIC，各用 24 个种子随机地发请求、完成请求、读文件、写块和陷入，每一步按定义核对合约里的句子。没有改过的代码每个种子都通过；这 50 条每一条都至少在 8 个种子里报出不符。另外两条改 `boot`，在宿主机上看不出来，在 QEMU 上启动 `tests/reads.rs`：内核没有让 PLIC 通知磁盘，或者通知了别的设备，等磁盘的进程都不再醒来。

目标是某一句合约的有 35 条。逐条把那一句从合约里去掉，再套用改坏的代码，写明的目标都不再失败。其余 17 条的目标是循环不变式、调用的前提或没有名字的后置条件，依据是上面的运行。

线程单独退出时的叫醒由两条守着。一条在退出时不叫醒，别人等的块已经到了，它还在等；一条在退出时多叫醒一个线程，而它等的块还在路上。两条都违反 `trap` 的 `sync` 里 93 号的那一句；没有改过的代码在同样的情形里通过，去掉 `sync` 之后写明的目标都不再失败。

改弱定义的 5 条各写一对引理。一条说表中的结局满足改弱的定义，它在改弱的定义上通过；另一条说这个结局与原来的定义矛盾，它在原来的定义上通过。

| 去掉的是什么 | 允许的错误结局 | 由什么拦下 |
| --- | --- | --- |
| `Attends` 里没有通知别的源的一句 | 内核还听着 7 号源 | `serve` 的循环不变式 |
| `Ripe` 的 `Sector` | 块已经到了，等它的线程不必叫醒 | `stirred_awake` |
| `Hopeful` 的 `Sector` | 有人等磁盘时，内核放弃并关机 | `poll_dead` |
| `Lined` 里已经读来的线与扇区相同的一句 | 线说块到了，缓冲区里是别的内容 | `lined_landed` |
| `Parked` 里不必再等的都已叫醒的一句 | 串口有字节，等它的线程还睡着 | `none_hears` |

几种“少说一句”没有列为反例，因为它们可以由别的子句推出：`trap` 的 `awake`，以及 `interrupt` 和 `poll` 的 `procs` 里的 `Awake`，由 `Stirred` 和 `store` 推出。它们仍然写在合约里，供下一次调用直接使用。

## 运行

在提交 `a812ed7` 上，`bazel build //kernel` 从空目录开始通过，用 71 秒；`scripts/rt2rs-check.sh` 和 `//sail/whole:sail_whole` 通过；`scripts/run-qemu.sh` 的各次启动都通过。与等磁盘有关的是 `tests/reads.rs`，它启动两次，由 `scripts/reads.py` 控制：

| 启动 | 核对什么 |
| --- | --- |
| 慢的盘：`computes` | 相邻两次读盘相隔 200 毫秒。一个进程每次读一块，另一个进程计算，各自打印时间。最近一次运行里 12 次读各用 111 到 202 毫秒，在这些读的期间，计算的进程一次也没有停过 20 毫秒以上。12 次读完之后它停了约 1.6 秒：读文件的进程结束时关掉最后一个描述符，内核要数这个文件还有几个名字，把根目录读一遍，这时轮询。一律轮询的内核通不过：计算的进程在每次约 200 毫秒的读里停了约 185 毫秒 |
| 慢的盘：`draws` | 一个进程同样每次读一块，另一个进程一张接一张地画满屏的图，每张都调用 `framebuffer_flush`。读到的每一块都与写入的相同；最后一张图由脚本截屏，逐像素核对；半数以上的读期间，至少有一张图从开始画到显示都在这次读之内。最近一次运行里 12 次读各用 110 到 201 毫秒，期间各显示了 75 到 140 张图。这台机器有显示设备，其余启动里没有 |
| 慢的盘：`cut`、`shut` | 读在等块时，文件被删除：描述符还开着，读到的仍是原来的内容。文件被清空，另一个文件随即写入：读返回 0，或者在清空之前已经读到原来的内容，都读不到另一个文件的内容。描述符被关掉：读返回 −1 |
| 慢的盘：`gone` | 线程等块时，它的进程被 `kill`，或随主线程退出。这样的进程比驱动的线多，之后别的读照常完成 |
| 慢的盘：`crowd`、`mixed`、`programs` | 同时读的进程比线多；一个线程读，另一个写同样的块，读到的每块都完整，不早于读开始时已经写完的那一版；别人等块时用 `exec` 装载程序。`crowd`、`mixed`、`gone` 在不限速时再各运行一次 |
| 读不出块的盘：`errors` | 一块一直读不出来，读它的调用每次都失败；另一块只失败一次，内核再读一次就得到它。同时读别的块的进程不受影响。启动后盘上的内容没有变 |

这两次启动连续重复了 20 遍，20 遍都通过。其间同样的 8 个核上在跑反例表：从第 5 遍起同时有四条反例在检查（一遍里是三条），前四遍至多一条，机器的平均负载从 5 升到 14。`computes` 的 240 次读各用 106 到 208 毫秒，这些读的期间计算的进程没有一次停过 20 毫秒以上，读数全是 0 毫秒。`draws` 的 240 次读各用 110 到 211 毫秒，每次读的期间都显示了 35 到 100 张完整的图。

测例不按固定的时间睡眠来判断结果。`computes` 失败时，脚本打印每次读用了多久、计算的进程停了多久；其余各部分失败时，程序以那一行的行号结束。

与显存合起来之后，内核栈用过的最大深度是 2,352 字节，出现在 ch6b、ch6、ch8b 的测例、`ch6_file3` 和 `tests/reads.rs` 限速的启动里；合并之前是 2,384 字节。

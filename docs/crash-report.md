# 断电一致报告

日期 2026-12-29。这是断电一致的第一个 PR：每个改盘的调用经过写前日志，断电之后每个事务或者全在，或者全不在。以前内核按任意次序直接写盘，也不要求磁盘落盘，断电可能留下 `mount` 拒绝的盘。

## 做了什么

| 部分 | 内容 |
| --- | --- |
| `log/` | 新的 crate，只依赖 `fs`。`commit` 把内存里的块作为一个事务写到盘上：写进日志的槽，flush，写头，flush，写到各自的位置，flush，清头，flush。`recover` 在启动时完成盘上已经提交的事务。`Logged` 是文件系统看到的设备：写只进内存里的日志，读先查日志 |
| `kernel/src/disk.rt` | 驱动接受 FLUSH 特性，多一种请求；写在途时不发 flush，flush 在途时不发写。设备不提供 FLUSH 时启动失败 |
| `kernel/src/hal.rt` | `publish` 发一个写，多一个前提：此后不论何时断电，下次启动恢复出来的文件系统或者是事务开始时的，或者是一个写都不丢时的。新方法 `disk_begin` 标出事务的开始，在胶水层里是空函数 |
| `kernel/src/store.rt` | `openat` 新建或清空文件、`linkat`、`unlinkat`、关闭描述符而归还一个文件，各是一个事务。写文件按 8 KiB 分段，每段一个；位置在文件末尾之后时，先按 8 KiB 一段补零，每段也是一个。每个调用是几个事务，由第二个 PR 证明，见 `docs/crash-steps-report.md`。启动先恢复，再挂载 |
| `fs/src/device.rt`、`write.rt` | `BlockDevice` 多一个方法 `settle`：到这里为止的写属于一个事务，现在做完。`purge` 在每个无名文件之后调用它 |
| 磁盘的格式 | 最后 64 块是日志：第一块是头，其余 63 块是槽。前面的部分仍是官方的 easy-fs 镜像，`scripts/build-image.sh` 在打包之后补 64 块 |

提交靠写头这一个扇区。头的第 0 个字是块数，后面是每块的位置。块数是 0、大于 63，或者有一个位置不在文件系统的部分里时，日志当作空的。

## 合约说什么

断电的模型在 `log/specs/Lib.antt`：盘有稳定的内容和还没有落盘的写；断电之后，每个扇区或者是稳定的内容，或者是其中某一个写的内容，各扇区互不相干（`Crash`）。

| 函数或定理 | 结论 |
| --- | --- |
| `publish`（HAL） | 前提 `Sure`：对断电可能留下的每一种盘，恢复之后的文件系统或者是 `before`，或者是一个写都不丢时的。`before` 只有 `disk_begin` 能改，改成那时断电会恢复出来的盘，所以调用者没有能随手填的参数 |
| `commit` | 返回时日志空了，盘上文件系统的部分是日志盖在原来的盘上；原来就空时盘的状态完全不变；不空时，从开始到返回的步骤是一次 `begin`，然后只有写和 flush |
| `recover`（启动） | 盘上文件系统的部分是恢复出来的那个，日志空了；日志本来就空时盘的状态完全不变；否则也是恰好一次 `begin` |
| `Logged` 的 `write_block` | 盘的状态不变。`settle` 之后日志空了，文件系统看到的不变 |
| `Stored`、`Mounted`（两次系统调用之间） | 没有未落盘的写，盘上和内存里的日志都是空的（`Synced`、`Blank`）：这时断电，盘上是什么就留下什么 |
| `boot` 的 `disk` | 挂载的是恢复之后的文件系统，与现在的盘的关系仍是 `Purged` |
| 系统调用的各子句 | 与以前相同，说的是盘上文件系统的部分（`image`），不包括日志 |
| `log/specs/Power.antt` 的 `survives` | 任意多次断电，包括恢复途中的，最后一次启动得到的或者是最后一次 `begin` 时的文件系统，或者是没有断电时的 |
| `atomic` | 在一个事务的任何一点断电，恢复出来的或者是事务开始时的，或者是事务做完时的 |
| `log/specs/Torn.antt` 的 `torn_two` | 同一次 `begin` 之内不经日志直接改两块的一个例子：日志从第 100 块开始，先改第 5 块并 flush，再改第 6 块，第二个写不满足 `publish` 的前提 |

`Disk` 的 ghost 状态 `trace` 记下启动以来的每个写、每次成功的 flush 和每次 `begin`，按次序，不丢掉任何一步。第二个 PR 用它把“系统调用进行到一半时断电”写成定理，见 `docs/crash-steps-report.md`。

### 只读的调用为什么不会写

`find`、`read`、`fstat`、`exec` 读程序这些调用用的是 `Device`，它不经过日志，`write_block` 会让内核停机。它们满足 `Mounted` 里的 `Clean`：缓存里没有改过而未写回的块。`fs` 的缓存只在换出或写回改过的块时才调用 `write_block`，只读的函数保持 `Clean`，所以走不到那里。合约保证的是结果：`Device` 的 `write_block` 若返回，盘的状态和内容必须都不变（`rest`），而代码里它从不返回；这些调用的 `OnlyRead` 说盘的内容、未落盘的写和步骤列表都不变。没有一条合约单独说“不会停在这里”，与别的停机一样，由运行检查：程序只读盘的各次启动都没有停机，盘也没有变。

## 合约的改动

基准是合入信号第一段之后的 main，`1cb16e4`。由逐个比较两个提交里 `kernel` 和 `fs` 的声明得出，`Rounds.antt` 另外逐条比较。

变弱的有三处：

| 声明 | 改前 | 改后 | 原因 |
| --- | --- | --- | --- |
| `Filled` 的第三句（HAL 的 `used_elem` 用它） | `ram q.status % 256 ≡ 0 → …`：状态为 0 时，缓冲区与扇区相同 | `q.flush ≡ false → ram q.status % 256 ≡ 0 → …` | flush 没有缓冲区 |
| `fs` 的 `purge`、`mount` 的 `kept` | `rest d.new ≡ rest d.old` | `base (rest d.new) ≡ base (rest d.old)`，另加 `settled d.new` | 归还无名文件时提交事务，日志下面的盘会变。`base` 是 `rest` 去掉盘的模型；`kept_by_settle` 和 `settle_spares` 说内存、借出的页、其余设备和盘的大小仍在其中 |
| `Rounds.antt` 的 `boot_ready` | 没有这个前提 | 多一个前提：`store.journal` 是 `Journal::EMPTY` | 内核对象多一个字段 |

`publish` 的新前提里，一个写的内容由新定义 `block` 给出：第 0 到 63 个字是缓冲区的，从第 64 个字起是 0。一个扇区只有 64 个字，所以前提没有提到缓冲区之后的内存。

意思换了说法的：下面各处原来说整张盘的扇区（`disk.sectors`），现在说文件系统的部分（`image disk`，即最后 64 块之前）。对文件和名字，两者说的相同；日志的 64 块不再提到。

| 在哪里 |
| --- |
| `boot` 的 `disk`、`program`，`trap` 的 `files`，`reap` 的 `disk`，`end_process`、`named` |
| `Mounted`、`Stored`、`ReadsFile`、`WritesFile`、`Opens`、`Links`、`Stats`、`Fetching`、`Filing`，`Execs`、`Spawns`、`Unnamed`、`Unloadable` |
| `store.rt` 的全部函数 |
| `Rounds.antt` 的 `kept_sectors`、`step_files`、`after_files`、`kill_leaves`、`kill_unmoved`、`kill_refused`、`kill_posts`、`signalling_open` 和它们引用的 `ToTouch`、`Stay`、`Unmoved`、`Ending` |

`boot` 的 `disk` 和 `program` 里的旧盘另外换成恢复之后的盘（`booted`）；盘的大小换成减去 64 之后的（`room`）。

其余的改动都变强，或者是新的：

| 声明 | 改动 |
| --- | --- |
| HAL 的 `publish` | 多一个前提 `Sure`（对调用者更严） |
| HAL 的 `disk_begin` | 新方法 |
| `Disk` | 多 `stable`、`pending`、`before`、`trace` |
| `Ask`、`Placed`、`Alone`、`lend`、`given_back` | 多 flush 一种请求；`Alone` 不许写和 flush 同时在途 |
| `accepted`、`Started`、`Wrong` | 接受第 9 位，并且必须有它 |
| `Untried` | 多两句：没有未落盘的写，读到的就是稳定的内容 |
| `Unmounted` | 多一句：内存里的日志是空的 |
| `Mounted`、`Stored` | 多 `Synced` 和 `Blank` |
| `OnlyRead`、`Collects`、`Serves` | 多说断电的模型和盘的大小不变 |
| `disk.rt` 的 `submit`、`finish`、`transfer`、`describe`、`claimed`、`start` | 多一个参数 `flush`，多说断电的模型怎样变 |
| `blocks.rt` 的 `start` | 多说盘至少 64 块、少于 2^32 块 |
| `store.rt` 的 `stretch`、`put`、`drop_name`、`free`、`release` | 前后的条件从 `Mounted` 换成 `Drafted`：事务还没有结束，改动在内存的日志里。`finish` 之后回到 `Mounted` |
| `mount` | `some` 多 `settled`；新子句 `untouched`：返回 `None` 时 `rest` 不变，所以被拒绝的镜像没有被写 |

`TRUST.md` 新增 A63 到 A68，改 A3、A4、A13、A20 和两行语义、两行转写。

### 与信号第一段合并时手工改过的

信号的第一段让 `sigprocmask`（135 号）也可能结束本进程。下面这些地方两边都改过：main 的一边把“不是 129”换成“不是发信号的调用”，或者多说信号；这里的一边把整张盘换成文件系统的部分。合并后两边的条款都在。

| 文件 | 声明 |
| --- | --- |
| `kernel/specs/Perform.antt` | `Spawns`、`Execs` |
| `kernel/specs/Store.antt` | `filing_quiet`、`filing_still`、`filing_spares` |
| `kernel/proofs/Rounds.antt` | `Unmoved`、`Ending` 两个定义；`step_files`、`kill_leaves`、`kill_unmoved` 的证明 |

`trap` 的 `files` 子句两边改在不同的行，由 git 自动合并，读过一遍。没有别的合约因为合并而变弱。

`sigprocmask` 结束进程时走 `end_process`，与 `exit` 和 `kill` 相同：`vacate` 逐个关闭描述符，归还一个没有名字的文件是一个事务，做完之后回到 `Synced` 和 `Blank`；`trap` 的 `store` 子句对每个系统调用都要求 `Stored`，其中有这两条。`tests/signals.rs` 的一个子进程开着一个 5,000 字节、没有名字的文件，由它的另一个线程解除屏蔽而结束；这个启动现在还核对关机之后日志是空的。`mutants/crash.tsv` 的最后一条让这条路留下一个没有提交的块，证明在 `after_here` 失败。

### 与处理函数、套接字和写窄的 `dispatch` 证明合并时手工改过的

下面的表写的是只有 UDP 套接字时的合并。加入 TCP 之后，归还套接字由 `net::hang` 做，连接因此另发一个 FIN；这一支仍不碰日志，见 `docs/tcp-report.md`。

main 后来有了信号的处理函数、信号跨多次陷入的定理、写窄的 `dispatch` 证明和 UDP 套接字。合并后的合约都来自两边之一，或者是两边条款的合写。

| 文件 | 声明 | 合并后 |
| --- | --- | --- |
| `kernel/src/store.rt` | `close` | 关闭描述符有三种结局：归还一个文件，是一个事务；归还一个套接字，把它的 `open` 设为假；其余情形什么都不做。后两种不碰日志 |
| `kernel/src/store.rt` | `vacate` | `leaves` 说盘上文件系统的部分（`image`），`queues` 说套接字随描述符归还（`Hangs`） |
| `kernel/specs/Perform.antt` | `Execs` | 信号按 `Renewed` 更新，程序从盘上文件系统的部分读出 |
| `kernel/specs/Devices.antt` | 一个说网卡状态的引理 | 收磁盘中断的合约多了一项，投影的序号跟着改 |
| `kernel/proofs/Links.antt` | `close`、`vacate` | 按三种结局重写；归还套接字的一支另证日志仍是空的（`Blank`） |
| `kernel/proofs/Store.antt` | `dispatch` 的 `connect` 一支 | 另证日志仍是空的，文件系统的部分用 `image` |
| `kernel/proofs/Devices.antt` | `kernel-trap-returns-clause-keys` | 两边原来都由自动策略证明，合并之后策略找不到，改为手工证明；`trap` 的合约没有动 |
| `kernel/proofs/Rounds.antt` | `boot_ready` | 前提里同时有空的日志和没有打开的套接字 |

处理函数跨多次陷入的定理（`kept_aside`、`handled`、`comes_back` 等，见 `docs/handler-rounds-report.md`）只说寄存器、信号的表和进程，与盘无关，陈述和证明都原样保留。

`sigaction`（134 号）也可能结束本进程，这时文件的归还与 `sigprocmask` 相同。

## 与设计的差别

| 设计 | 这里 | 原因 |
| --- | --- | --- |
| ghost 状态 `begins`，只记每次 `begin` 时的盘 | `trace`，记全部步骤 | 第二个 PR 要用。两种写法都量过，代码读数多 570 |
| `write` 每段最多 8 KiB，补零没有单独说 | 位置在末尾之后时，补零也按 8 KiB 分段，各是一个事务 | 一次补几百块，一个事务装不下 |
| `purge` 整个是一个事务 | 每个无名文件一个 | 文件多时，一个事务装不下 |
| 用 QMP 在 `tests/writes.rs` 运行的中途退出三次 | 同样三次，另加一次在补零的中途（`tests/grows.rs`） | 检查补零的事务 |
| 没有提到读日志出错和太小的盘 | 各加一次启动 | 是新的停机情形 |

## 断电之后程序看到什么

一次 `write` 写到一半时断电，前面的各段在，后面的不在。从文件末尾之后很远处开始写时，断电可能留下已经变长、多出来的部分全是 0、数据一个字节也没有的文件；`tests/grows.rs` 检查的就是这种情形。`write` 返回之后，写的内容已经稳定。

## 没有机器检查的部分

- 一次系统调用由几个事务组成。`commit` 的合约说一次提交恰好一个事务，两次调用之间没有剩下的，`publish` 的前提管着每一个写；把它们合成“这次调用的中途断电，留下的是调用之前或之后的盘”，是第二个 PR 做的。在这个 PR 里没有合约限制 `disk_begin` 调几次，下面的三个实验说明这个缺口有多大。实验的代码没有提交。

| 改坏的写法 | 结果 |
| --- | --- |
| `segment` 每写一块就提交一次，一段 8 KiB 因此分成十几个事务 | `bazel build //kernel` 通过。只有循环的证明要跟着改，合约和循环不变式都没有动 |
| `finish` 在日志里恰好有两块时不调 `commit`：`begin`，直接写第一块，flush，`begin`，直接写第二块，flush。两块之间断电，只有第一块变了 | `bazel build //kernel` 通过。新函数的合约与 `commit` 相同，少 `none` 和 `once` 两句，多一个前提：恰好两块。`store.rt` 的合约没有用到 `once`，所以现有的合约都没有动 |
| 驱动的 `Medium::write` 在每次发出写之前调 `disk_begin` | 证明失败。`Medium::write` 的合约说盘的状态只多这一个写，`begin` 会改 `before` 和 `trace`；`disk_begin` 要求没有未落盘的写，这里也得不到 |

第二个 PR 让 `finish` 和各入口的合约说明 `trace` 怎样变，前两种写法在那里是反例。
- 日志够用。日志装不下时内核在提交之前停机，盘上是事务开始之前的内容。各调用的最坏块数是手数的，见下表，都不超过 63。
- 设备拒绝写或 flush 之后盘上是什么（A68）。内核停机，模型不描述它。
- 上次运行只是结束了 QEMU 进程，宿主在这次启动之后、第一次 flush 之前断电（A66）。
- 一个扇区的写在断电时是原子的（A63）。`scripts/cut.py` 结束的是 QEMU 进程，宿主没有断电，检查到的是“之后的写都没有发生”，检查不到乱序和丢失的写；这两者由模型和 `publish` 的前提管，第三个 PR 的 `scripts/crash.py` 从写的记录做出这样的盘来启动，见 `docs/cut-report.md`。
- 内核栈的深度是实测。

| 一个事务 | 最坏写多少块（手数） |
| --- | --- |
| `write` 的一段 | 43：数据 17，间接块 4，inode 1，位图至多 21。14,000 块的镜像只有 4 块位图，所以是 26 |
| 补零的一段 | 与上面相同 |
| 新建文件 | 11：目录项所在的块 1，间接块 3，目录和文件的 inode 2，inode 位图 1，数据位图至多 4 |
| `linkat` | 9：同上，没有文件的 inode 和 inode 位图 |
| `unlinkat`、关闭而归还，清空文件 | 目录项 1，inode 1，inode 位图 1，数据位图。内核装得下的镜像至多 131,072 个数据块，位图 32 块，合计 35 |

## 读数

| | 上限 | 合入 UDP 之后的 main | 现在 | 变化 |
| --- | --- | --- | --- | --- |
| 代码 | 1,500,000 | 1,035,338 | 1,082,381 | +47,043 |
| 其他 | 150,000 | 104,415 | 108,136 | +3,721 |

设计的估计是代码 55,000（中值）。

## 内存

这张表是合并信号第一段之前量的，两边都没有信号。

| | 合入网卡之后的 main | 现在 |
| --- | --- | --- |
| `.bss` | 135,184 字节 | 135,184 字节 |
| `.data` | 388,408 字节 | 420,928 字节 |
| 内核栈实测最深 | 2,800 字节 | 2,720 字节 |

多出的 `.data` 是内存里的日志：63 块数据和它们的位置，32,520 字节，在内核对象里。内核栈在有网卡的启动里最深；没有网卡的各次启动里，最深的从 2,248 字节变成 2,552 字节。

合入处理函数和 UDP 之后，`.text` 是 90,100 字节，`.bss` 是 135,184 字节，`.data` 是 559,936 字节。内核栈在 `tests/datagrams.rs` 和参考测例 `udp` 的启动里最深，5,040 字节，合并之前的 main 是 5,024 字节；没有网卡的各次启动里最深 2,744 字节，main 是 2,680 字节。

## 运行

以下检查都在最后的代码上通过：`bazel build //kernel` 从空目录开始、不用共享的结果；`scripts/rt2rs-check.sh`；`scripts/run-qemu.sh` 的 92 次启动；`//sail/whole:sail_whole`；`sail/mutants.tsv` 的 8 条都在写明的目标上失败。

新加的启动：

| 启动 | 核对什么 |
| --- | --- |
| 63 块的盘 | 报告盘太小或太大，关机 |
| 日志的头读不出来，文件系统的第一块读不出来 | 各自报告后停机 |
| 没有给日志留地方的镜像 | 与别的损坏的镜像一样被拒绝，盘不变 |
| 日志里有一个事务，超级块和根目录的第一块只在日志里 | 启动把它们写回，文件系统的部分与原来的镜像逐字节相同 |
| 头写着 64 块，或者写着日志自己的块 | 日志当作空的，盘不变，照常启动 |
| `tests/writes.rs` 写到第 300、4,000、16,000 次之后让 QEMU 退出 | 留下的盘能再启动，测例照样通过 |
| `tests/grows.rs`，补零的中途让 QEMU 退出 | 下次启动只看到一段零，长度是 8 KiB 的倍数，短于开始写的位置 |

在 QEMU 10.2.1 上另外核对过 flush：驱动接受 FLUSH 之后，每个 flush 请求引起一次 `fdatasync`，状态是 0，见 `TRUST.md` 的 A65。

启动的用时，同一台机器，同样的 8 个核，合并信号第一段之前量的。合入处理函数和 UDP 之后，92 次启动合计 228.0 秒：

| | 合入网卡之后的 main | 现在 |
| --- | --- | --- |
| 启动次数 | 66 | 81 |
| 各次启动合计 | 325.4 秒 | 227.8 秒 |
| 检查器的 ch6，两次 | 22.1、22.2 秒 | 9.8、9.9 秒 |
| `ch6_file3`，两次 | 22.6、17.1 秒 | 4.4、4.4 秒 |
| `tests/links.rs` 的第一次 | 15.0 秒 | 9.0 秒 |
| `tests/writes.rs` 的第一次 | 44.4 秒 | 7.1 秒 |
| `ch7b_run_pipe_test`，几乎不写盘 | 49.2 秒 | 35.6 秒 |

写盘的启动变快了。以前驱动不接受 FLUSH，QEMU 因此在每个写之后都做一次 `fdatasync`；现在只在 flush 时做。每次的数只量过一两遍，几乎不写盘的一次也差了 14 秒，可见机器当时的负载也有影响；两者各占多少没有分开量。

## 反例

新增 54 条，在 `mutants/crash.tsv`，全表从 main 的 1,490 条变为 1,544 条。另有 18 条旧反例因为代码移动而改写了替换式或目标，坏处没有变：`disk.tsv` 3 条，`kernel.tsv` 11 条，`reads.tsv` 4 条。`scripts/mutants.py` 认识新的 crate `log`，此外没有改。

合并信号第一段之前，全表 1,343 条跑过一遍：1,340 条在写明的目标上失败，其余 3 条也没有通过证明，但失败的不是写明的目标。这 3 条都是旧反例，一条的目标改了名，两条的替换式只有一部分还适用；改正之后单独重跑，都在写明的目标上失败。当时表里的 1,295 条旧反例在 main 上和这里改动的行逐条比较过：没有改写的，改动相同，或者只差因这次的改动而不同的上下文。

合并之后重跑了受影响的 711 条：改信号那次改过的文件、`fs/src/check.rt`、`log/src/lib.rt` 和 `kernel/src/store.rt` 的全部反例，加上 `signals.tsv`、`kill.tsv` 和 `crash.tsv`。8 个核、同时四条，3,026 秒，711 条都在写明的目标上失败。

合入处理函数、写窄的证明和 UDP 之后，1,544 条都能套用。重跑了 256 条：`crash.tsv` 的 54 条，目标是 `Rounds.antt` 里的定理的全部反例，以及两边的改动交汇处的反例，主要在 `close`、`vacate`、`release`、`end_process`、`trap`、`poll` 和 `reap` 上，大多每个目标取一条。它们都在写明的目标上失败。全表由 GitHub 的 `mutants` 工作流在这个分支上跑。

设计的反例表里的每一条都在其中，只有一条不是反例：`write` 的一段取 64 块时，证明不会失败，因为日志满了是运行时停机。

新增和改写的 72 条都有违反合约的直接证据。取得的程序和引理不在仓库里，读者不能重跑。

改代码的 69 条里，`sigprocmask` 的一条由引理说明：改坏之后日志里留着一块，而 `Stored` 要求是 0 块。其余 68 条：把擦除后的 `fs`、`log` 和 `kernel` 编到宿主机上，接一个模拟的 virtio 磁盘。它检查每个发出的请求（描述符、扇区、同时在途的请求、先有 `fence`），按随机的次序完成请求，记下稳定的内容和没有落盘的写。每发出一个写，就对断电可能留下的盘抽查：一个都没有落盘、只有一个落盘、只有一个丢失，再加 9 次随机的选取；对每一种盘按日志的格式另写的恢复程序算出结果，与 `publish` 的前提比较。上面随机地调用 `openat`、写、读、关闭、`linkat` 和 `unlinkat`，每次之后用另写的读盘程序核对名字、内容、位图和两次调用之间的条件，再从调用中途的一张断电的盘启动一次，核对文件是调用之前的或之后的。日志、恢复和驱动各另有固定的情形，包括 63 块满的日志、第 64 块、头不合格的盘、不提供 FLUSH 的设备、63 块的盘、拒绝写和拒绝 flush，以及日志里有一块时挂载一个坏镜像。没有改过的代码 60 个种子（约 9,600 次调用）都没有不符；68 条反例每一条都报出不符。

改弱定义的 3 条（`aside` 和 `rest` 各少说一样：盘的大小、借出的页、其余设备的队列）各写一对引理：一条说两个只在这一样上不同的状态算作相同，另一条说它们不同。原来的定义只通过后一条，改弱的定义只通过前一条。

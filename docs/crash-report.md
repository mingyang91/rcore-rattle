# 断电一致报告

日期 2026-12-27。这是断电一致的第一个 PR：每个改盘的调用经过写前日志，断电之后每个事务或者全在，或者全不在。以前内核按任意次序直接写盘，也不要求磁盘落盘，断电可能留下 `mount` 拒绝的盘。

## 做了什么

| 部分 | 内容 |
| --- | --- |
| `log/` | 新的 crate，只依赖 `fs`。`commit` 把内存里的块作为一个事务写到盘上：写进日志的槽，flush，写头，flush，写到各自的位置，flush，清头，flush。`recover` 在启动时完成盘上已经提交的事务。`Logged` 是文件系统看到的设备：写只进内存里的日志，读先查日志 |
| `kernel/src/disk.rt` | 驱动接受 FLUSH 特性，多一种请求；写在途时不发 flush，flush 在途时不发写。设备不提供 FLUSH 时启动失败 |
| `kernel/src/hal.rt` | `publish` 发一个写，多一个前提：此后不论何时断电，下次启动恢复出来的文件系统或者是事务开始时的，或者是一个写都不丢时的。新方法 `disk_begin` 标出事务的开始，在胶水层里是空函数 |
| `kernel/src/store.rt` | `openat` 新建或清空文件、`linkat`、`unlinkat`、关闭描述符而归还一个文件，各是一个事务。写文件按 8 KiB 分段，每段一个；位置在文件末尾之后时，先按 8 KiB 一段补零。启动先恢复，再挂载 |
| `fs/src/device.rt`、`write.rt` | `BlockDevice` 多一个方法 `settle`：到这里为止的写属于一个事务，现在做完。`purge` 在每个无名文件之后调用它 |
| 磁盘的格式 | 最后 64 块是日志：第一块是头，其余 63 块是槽。前面的部分仍是官方的 easy-fs 镜像，`scripts/build-image.sh` 在打包之后补 64 块 |

提交靠写头这一个扇区。头的第 0 个字是块数，后面是每块的位置。块数是 0、大于 63，或者有一个位置不在文件系统的部分里时，日志当作空的。

## 合约说什么

断电的模型在 `log/specs/Lib.antt`：盘有稳定的内容和还没有落盘的写；断电之后，每个扇区或者是稳定的内容，或者是其中某一个写的内容，各扇区互不相干（`Crash`）。

| 函数或定理 | 结论 |
| --- | --- |
| `publish`（HAL） | 前提 `Sure`：对断电可能留下的每一种盘，恢复之后的文件系统或者是 `before`，或者是一个写都不丢时的。`before` 只有 `disk_begin` 能改，改成那时断电会恢复出来的盘，所以调用者没有能随手填的参数 |
| `commit` | 返回时日志空了，盘上文件系统的部分是日志盖在原来的盘上；原来就空时盘的状态完全不变；不空时，从开始到返回的步骤是一次 `begin`，然后只有写和 flush（`Once`） |
| `recover`（启动） | 盘上文件系统的部分是恢复出来的那个，日志空了；日志本来就空时盘的状态完全不变；否则也是恰好一次 `begin` |
| `Logged` 的 `write_block` | 盘的状态不变。`settle` 之后日志空了，文件系统看到的不变 |
| `Stored`、`Mounted`（两次系统调用之间） | 没有未落盘的写，盘上和内存里的日志都是空的（`Synced`、`Blank`）：这时断电，盘上是什么就留下什么 |
| `boot` 的 `disk` | 挂载的是恢复之后的文件系统，与现在的盘的关系仍是 `Purged` |
| 系统调用的各子句 | 与以前相同，说的是盘上文件系统的部分（`image`），不包括日志 |
| `log/specs/Power.antt` 的 `survives` | 任意多次断电，包括恢复途中的，最后一次启动得到的或者是最后一次 `begin` 时的文件系统，或者是没有断电时的 |
| `atomic` | 在一个事务的任何一点断电，恢复出来的或者是事务开始时的，或者是事务做完时的 |
| `log/specs/Torn.antt` | 不经日志直接改两块，满足不了 `publish` 的前提，不论先写哪一块 |

`Disk` 的 ghost 状态 `trace` 记下启动以来的每个写、每次成功的 flush 和每次 `begin`，按次序，不丢掉任何一步。第二个 PR 用它把“系统调用进行到一半时断电”写成定理；现在各系统调用的合约还没有说一次调用是几个事务，见“没有机器检查的部分”。

### 只读的调用为什么不会写

`find`、`read`、`fstat`、`exec` 读程序这些调用用的是 `Device`，它不经过日志，`write_block` 会让内核停机。它们满足 `Mounted` 里的 `Clean`：缓存里没有改过而未写回的块。`fs` 的缓存只在换出或写回改过的块时才调用 `write_block`，只读的函数保持 `Clean`，所以走不到那里。合约保证的是结果：`Device` 的 `write_block` 若返回，盘的状态和内容必须都不变（`rest`），而代码里它从不返回；这些调用的 `OnlyRead` 说盘的内容、未落盘的写和步骤列表都不变。没有一条合约单独说“不会停在这里”，与别的停机一样，由运行检查：程序只读盘的各次启动都没有停机，盘也没有变。

## 合约的改动

基准是 `2261488`。由逐个比较两个提交里 `kernel` 和 `fs` 的声明得出，`Rounds.antt` 另外逐条比较。

变弱的有三处：

| 声明 | 改前 | 改后 | 原因 |
| --- | --- | --- | --- |
| `Filled` 的第三句（HAL 的 `used_elem` 用它） | `ram q.status % 256 ≡ 0 → …`：状态为 0 时，缓冲区与扇区相同 | `q.flush ≡ false → ram q.status % 256 ≡ 0 → …` | flush 没有缓冲区 |
| `fs` 的 `purge`、`mount` 的 `kept` | `rest d.new ≡ rest d.old` | `base (rest d.new) ≡ base (rest d.old)`，另加 `settled d.new` | 归还无名文件时提交事务，日志下面的盘会变。`base` 是 `rest` 去掉盘的模型；`kept_by_settle` 和 `settle_spares` 说内存、借出的页、其余设备和盘的大小仍在其中 |
| `Rounds.antt` 的 `boot_ready` | 没有这个前提 | 多一个前提：`store.journal` 是 `Journal::EMPTY` | 内核对象多一个字段 |

意思换了说法的：下面各处原来说整张盘的扇区（`disk.sectors`），现在说文件系统的部分（`image disk`，即最后 64 块之前）。对文件和名字，两者说的相同；日志的 64 块不再提到。

| 在哪里 |
| --- |
| `boot` 的 `disk`、`program`，`trap` 的 `files`，`reap` 的 `disk`，`end_process`、`named` |
| `Mounted`、`Stored`、`ReadsFile`、`WritesFile`、`Opens`、`Links`、`Stats`、`Fetching`、`Filing`，`Execs`、`Spawns`、`Unnamed`、`Unloadable` |
| `store.rt` 的全部函数 |
| `Rounds.antt` 的 `kept_sectors`、`step_files`、`after_files`、`kill_leaves`、`kill_refused` 和它们引用的 `ToTouch`、`Stay` |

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
| `mount` 的 `some` | 多 `settled` |

`TRUST.md` 新增 A63 到 A68，改 A3、A4、A13、A20 和两行语义、两行转写。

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

- 一次系统调用由几个事务组成。`commit` 的合约说一次提交恰好一个事务，两次调用之间没有剩下的，`publish` 的前提管着每一个写；把它们合成“这次调用的中途断电，留下的是调用之前或之后的盘”，在第二个 PR。
- 日志够用。日志装不下时内核在提交之前停机，盘上是事务开始之前的内容。各调用的最坏块数是手数的，见下表，都不超过 63。
- 设备拒绝写或 flush 之后盘上是什么（A68）。内核停机，模型不描述它。
- 上次运行只是结束了 QEMU 进程，宿主在这次启动之后、第一次 flush 之前断电（A66）。
- 一个扇区的写在断电时是原子的（A63）。`scripts/cut.py` 结束的是 QEMU 进程，宿主没有断电，检查到的是“之后的写都没有发生”，检查不到乱序和丢失的写；这两者由模型和 `publish` 的前提管。
- 内核栈的深度是实测。

| 一个事务 | 最坏写多少块（手数） |
| --- | --- |
| `write` 的一段 | 43：数据 17，间接块 4，inode 1，位图至多 21。14,000 块的镜像只有 4 块位图，所以是 26 |
| 补零的一段 | 与上面相同 |
| 新建文件 | 11：目录项所在的块 1，间接块 3，目录和文件的 inode 2，inode 位图 1，数据位图至多 4 |
| `linkat` | 9：同上，没有文件的 inode 和 inode 位图 |
| `unlinkat`、关闭而归还，清空文件 | 目录项 1，inode 1，inode 位图 1，数据位图。内核装得下的镜像至多 131,072 个数据块，位图 32 块，合计 35 |

## 读数

@@READINGS

## 内存

| | 合入网卡之后的 main | 现在 |
| --- | --- | --- |
| `.bss` | 135,184 字节 | 135,184 字节 |
| `.data` | 388,408 字节 | 420,928 字节 |
| 内核栈实测最深 | 2,800 字节 | 2,720 字节 |

多出的 `.data` 是内存里的日志：63 块数据和它们的位置，32,520 字节，在内核对象里。内核栈在有网卡的启动里最深；没有网卡的各次启动里，最深的从 2,248 字节变成 2,552 字节。

## 运行

@@RUNS

## 反例

@@MUTANTS

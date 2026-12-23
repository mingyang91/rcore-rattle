# 只读文件系统报告：从磁盘装载程序，openat 和 read

日期 2026-12-24。这是 ch9 的第三步。内核不再带应用：程序和数据都是盘上 easy-fs 镜像里的文件。内核还不写盘。

## 做了什么

| 部分 | 内容 |
| --- | --- |
| `fs/src/check.rt` | `mount`：按超级块算出各部分的位置，检查整张盘。合格时返回位置，否则返回 `None` |
| `fs/src/store.rt` | `find`（名字到 inode 号）、`length_of`、`read`（一次至多读到当前块的末尾） |
| `fs/specs` | 盘上的字就是模型（`v b w`），不另建模型。`Volume.antt` 说一个文件的块，`Store.antt` 说目录、内容和整个镜像的不变式 `Sound`，`Check.antt` 是挂载的循环用的引理 |
| `kernel/src/store.rt` | `Kernel` 的字段 `store`：描述符表、文件系统的位置、块缓存、磁盘驱动和 128 KiB 的程序缓冲区。`start`、`load`、`open`、`read` |
| `kernel` 其他 | `boot`、`exec`、`spawn` 从文件装载；56 号 `openat`；`read` 按描述符指的是标准输入还是文件分开；`fork`、`dup` 得到的描述符与原来的共用读的位置 |
| 胶水层 | 删去 `link_app.S` 和 `Hal` 的 `apps`、`app_count`、`app`，删去 `loader::find`。内核映像与测例无关 |
| 脚本 | `build-image.sh` 打包镜像，`bad-images.py` 做坏镜像，`run-qemu.sh` 从镜像启动 |

## 合约说什么

| 函数或调用 | 结论 |
| --- | --- |
| `mount` | 返回 `Some(l)` 时 `Image l` 成立；返回 `None` 时任何 `l` 都不使 `Image l` 成立。盘不变 |
| `find` | 找到的 inode 号在目录里确实叫这个名字；说没有时确实没有；设备拒绝时才返回 `Refused` |
| `fs::store::read` | 读到的字节数正好是缓冲区、文件剩下的部分和当前块剩下的部分里最小的，内容是文件的内容 |
| `openat` | 成功时名字对应的文件被打开在最小的空号上，只读，位置为 0。失败时有一条写明的原因：带了标志、路径读不出、没有这个文件、没有空号或空表项、设备拒绝 |
| `read` 文件 | 从记着的位置起读到长度或文件末尾，字节与文件相同，别的内存不变，位置前移读到的字节数。缓冲区有一部分用户态不能写时什么都不做 |
| `boot`、`exec`、`spawn` | 装载的是写明名字的那个文件的全部内容（`FileAt`）。`exec`、`spawn` 说没有这个程序时，确实没有，或者超过 128 KiB，或者设备拒绝 |

`Stored`（`kernel/specs/Store.antt`）是两次调用之间内核文件部分的不变式：描述符的计数对（`Tabled`），驱动空闲，缓存里没有盘上没有的改动，盘上是合格的镜像，打开着的文件都是盘上的文件。`boot` 建立它，`trap`、`reap` 和 `poll` 保持它。`Rounds.antt` 的 `after_files` 说任意多步之后每个扇区和镜像各部分的位置都与开始时相同。

## 与设计的差别

| 设计 | 这里 | 原因 |
| --- | --- | --- |
| `Image` 允许还开着的无名文件（`opened`） | 每个在用的 inode 都要有名字 | 设计写明这一步取 `opened` 恒为假，这里直接删去这个参数 |
| `Program`、`NoProgram` | 沿用原名 `Named`、`Unnamed`，内容是设计的 | 原名换了定义，不留两套 |
| `Filing` 在 `Files.antt` | 在 `kernel/specs/Store.antt`，与 `Stored` 一起 | 它提到盘和缓存 |
| 检查镜像和读文件写在一个模块 | 分成 `check` 和 `store` | 两者的规格和证明没有多少共用 |
| `openat` 的标志表 | 只接受 0，只写和读写也返回 −1 | 还不能写文件；设计只说带 CREATE 或 TRUNC 的返回 −1。这是临时限制，加入写文件时放开 |
| `blocks::start` 启动时读第一个扇区 | 只启动磁盘 | `mount` 读超级块，读不出来时停机 |
| 打包用官方 `easy-fs` 的 ch9 分支 | 用 ch6 分支 | 检查器的 14,000 块打包程序 `easy-fs-fuse.rs` 配的是没有中断方法的接口；两个分支的 `layout.rs` 只差注释 |
| `reap` 的 `dev` 改弱；磁盘部分没有逐字写出 `trap`、`reap` 的 `disk` 子句 | PR 28 的 `disk` 子句从“驱动和磁盘都不变”改为“扇区不变”（`trap`：原因不是系统调用时磁盘仍不变） | `openat`、`read` 在 `trap` 里读盘，`exec`、`spawn` 在 `reap` 里读盘。驱动空闲由 `Stored` 保证。相对设计没有变弱 |
| `read_name` 要求没有借出的页 | 只要求借出的页不在用户能到的地方 | `openat` 在 `trap` 里读名字，这时 TrapContext 页正借给 `trap` |

## 合约没有说的

`openat` 和 `read` 的合约允许：设备在这次调用里拒绝过任何一块，就返回失败或短计数，没有要求是哪一块。合约只说返回之后的情况，所以总是停机的 `mount`、`load` 也满足合约，由 QEMU 上的启动排除。`mount` 在数据块多于 131,072 或 inode 数达到 2^32 时停机。`fs` 的 `check` 和 `store` 用 Rust 方言，越界和溢出在运行时 panic，不是证明目标。

## 运行

`scripts/run-qemu.sh`：镜像里是 ch2 到 ch5 的测例、ch6b 的几个、本仓库的 `tests/`，外加 1,200 字节的 `filea`。ch5b 和 ch5 的检查器、原有的各次启动都通过；shell 里运行 `ch6b_cat` 和 `tests/files.rs`。六张坏镜像（漏记一块、多记一块、两个文件共用一块、重名、没有名字的文件、大小超过块）都在启动时被拒绝。每次启动前重新打包，启动后盘上内容不变。内核栈用过的最大深度是 1,280 字节。

## 反例

本步为代码新增 25 条：`mutants/fs.tsv` 的 “Mounting an image” 一节 10 条，`mutants/kernel.tsv` 的 “Programs and files from the disk” 一节 13 条和装载那两行。它们违反的多是整个子句，把子句去掉、目标随之消失说明不了什么，所以另取直接的证据：

- `fs.tsv` 的 10 条：把反例之后的代码擦除，在内存里的磁盘上运行。原来的代码通过全部检查，每条反例都至少在一处得到合约不允许的结果。
- `kernel.tsv` 的 13 条：把反例之后的内核在 QEMU 上启动，观察到合约不允许的结果（应当能打开或运行的打不开、读到别的字节、应当返回 −1 的读成功、启动的不是初始进程、盘被改写）。
- `openat` 给出能写的描述符、`load` 只给一半程序这两条，在 QEMU 上看不出区别或只表现为停机，用 AnTT 引理证明反例的结果与那一句矛盾。

原有的反例里，三条磁盘反例守的句子移进了 `Stored`，目标名随之改变，同样用引理证明改坏后的驱动状态不满足 `Driven`。检验用的程序、脚本和引理不在仓库里。

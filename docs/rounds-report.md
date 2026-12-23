# 跨多次陷入的定理

日期 2026-12-23。定理在 `kernel/proofs/Rounds.antt`。

## 要补的缺口

`boot`、`trap`、`reap` 的合约各说一次调用。Rattle 检查每个函数满足自己的合约，但胶水层不在证明里，所以没有检查过一个入口保证的够不够下一个入口要求的。跨多次陷入的结论，例如退出码从 `exit` 到 `waitpid` 不变，以前靠人工推理。

## 一步

`Step` 是当前任务的一轮，加上内核对这次陷入的处理。它的各项就是全部假设：

| 项 | 内容 | 依据 |
| --- | --- | --- |
| `turn` | 从 `trap_return` 的跳转开始，跑完 `__restore`；用户态任意运行；硬件陷入；跑完 `__alltraps` | CPU 模型和用户态的假设（A11），跳板的指令（A12） |
| `turn` 的 `enters` | 跳转时 `satp`、`a0` 到 `a2`、特权级和 SIE | 胶水层（A1、A3） |
| `turn` 的 `from_kernel`、`to_kernel` | HAL 的 `mem` 与 hart 看到的内存相同 | HAL 的内存模型（A4、A8） |
| `lends` | 借给 `trap` 的 `ctx` 是当前任务那一页的内容，`lent` 是它的帧 | 胶水层（A3） |
| `traps` | `trap` 的 `requires` 成立时，它的 `ensures` 成立 | 已证明的合约 |
| `returns` | 归还后，这一页是 `ctx` 最后的值，别的地址不变，没有借出的页 | 胶水层（A3、A4） |
| `reaps` | `reap` 的 `requires` 成立时，它的 `ensures` 成立 | 已证明的合约 |

`traps` 和 `reaps` 直接引用 Rattle 从 `kernel.rt` 生成的合约。它们写成“前提成立才有结论”，所以定理要先证明前提，才能用结论。

## 结论

| 定理 | 说明 |
| --- | --- |
| `boots` | `boot` 之后的状态满足 `Rests`：可以运行一个任务或关机，各个不变式成立，没有留下的请求，跳板在原位 |
| `step_rests` | 从 `Rests` 出发的一步里，`trap` 和 `reap` 的每一条前提都成立，走完仍是 `Rests` |
| `after_rests` | 任意多步之后仍是 `Rests`。所以在每个还要运行任务的时刻，进程内存互相隔离，每一帧都有主，TrapContext 页都能回到内核，描述符表的计数都对，只有活着的进程有描述符。进程表只会变老：旧 pid 还在原来那一项，僵尸仍是僵尸，退出码不变 |
| `never_again` | 退出的进程不再运行。陈述是：一个已经发出的 pid，如果此刻没有活着的进程持有它，以后要运行的进程就都不是它。不论父进程有没有回收它，也不论它在表里的那一项后来给了谁 |
| `same_process` | pid 不重复。以后带着一个旧 pid 的进程，在表里还是当时那一项 |
| `exit_reaches` | 进程以退出码 c 结束（自己调用 `exit`，或被内核结束），任意多步之后 `waitpid` 返回它的 pid 时，写给父进程的四个字节就是 c |
| `after_others` | 没有轮到一个活任务的任意多步之后，它的表项、页表、用户内存和 TrapContext 页都没有变 |
| `unnoticed` | 时钟中断不被察觉。被中断的任务下次开始运行时，x1 到 x31 与陷入那一刻相同，`pc` 是陷入那一刻的 `pc` 清掉最低位；它当时能访问的每个地址，仍以同样的权限通到同样的字节。中间隔了多少步都可以 |
| `boot_ready` | 调度器、进程表和描述符表取 `Sched::EMPTY`、`Family::EMPTY` 和 `Table::EMPTY`、没有请求的内核对象，满足 `boot` 的前提。三个常量的值直接取自代码 |
| `turn_exists`、`step_open` | hart 和胶水层的假设与合约的前提相容，见下一节 |
| `filing_open` | `trap` 的合约允许 `dup`、`close` 对描述符表做的每一种改动，都与 `trap` 的其余子句相容，见 `docs/descriptors-report.md` |

`trap` 要求的前提由哪里来：

| 前提 | 来自 |
| --- | --- |
| `AtTrap` | `boot`、`reap` 的无名子句 |
| `Inv`、`Entry` | `boot`、`reap` 的 `isolated`、`entry`，再由 `turned` 带过用户态，它用的是 `Round` |
| `NoLeak` | `boot`、`reap` 的 `frames`，再由 `turned` 带过用户态 |
| `Procs`、没有请求、`Breaks` | `boot`、`reap` 的 `procs`、`breaks` |
| 描述符表的 `Tabled` | `boot`、`reap` 的 `store`。它只说内核对象，用户态和胶水层不改 |
| `LentCurrent` | `lends` |

`reap` 要求的前提由哪里来：

| 前提 | 来自 |
| --- | --- |
| `Picked`、`LiveUnlessExited`、`Reapable`、`Swept`、`Paced` | `trap` 的无名子句 |
| `Inv`、`Entry`、`NoLeak` | `trap` 的 `entry` 和 `frames`，用在归还之后的内存上。它要的四个字段由 `context` 和 `returns` 给出 |
| `Procs`、`Breaks`、有请求则 `AtTrap` | `trap` 的 `procs`、`breaks`、`request` |
| 描述符表的 `Tabled` | `trap` 的 `store` |
| 没有借出的页 | `returns` |

## 假设会不会互相冲突

如果 `Step` 的各项互相矛盾，上面的定理就都是空话。`step_open` 说，从任何可以运行任务的状态出发，不论陷入的原因是什么：

1. 存在 hart 的一轮、一个平台状态和一个 `ctx`，使 `trap` 的前提成立；
2. `trap` 的合约允许的每个结果之后，都存在归还 TrapContext 页后的平台状态，使 `reap` 的前提成立；
3. `reap` 的合约允许的每个结果，都与前面的各项合成一个 `Step`。

所以 hart、胶水层和两份合约的前提之间没有冲突。

它有一个写在定理里的前提 `platform`：任意的内存和任意的借出帧，都有一个平台状态与之对应。用到两次：

| 用在哪里 | 平台状态 | 对应 |
| --- | --- | --- |
| 陷入之后 | 内存是 `__alltraps` 留下的，借出的是当前任务的 TrapContext 帧 | A3（借出），A4、A8（`mem` 就是真实内存），A11（跳板和用户态留下什么） |
| 归还之后 | 内存除这一页以外与 `trap` 返回时相同，这一页是 `ctx` 最后的内容，没有借出的页 | A3（归还），A4（`TrapContext` 的布局见转写清单） |

`platform` 自己没有矛盾：把平台取成“内存加借出的帧”这样一对，它就成立。它对任意内存说话，包括字超过 64 位的内存，所以不是对部署平台的描述。另外两个前提是表的长度，任务表 64 项，`ctx'.x` 32 项，都是类型里写的。

没有证明的有两件：

- 存在一个可以运行任务的状态，即满足 `Rests … (Run i)` 的内核对象和内存。
- `trap` 和 `reap` 的合约在前提成立时总有结果。代码通过了证明，说明的是返回时满足合约，没有说明一定返回。

内核在 QEMU 上启动、运行测例和关机，每次调用都返回了，这是旁证。

`boot` 的前提里，关于内核对象的几条由 `boot_ready` 证明。`Kernel::EMPTY` 确实由那三个常量和 `Request::Nothing` 组成，这一点靠读代码（`TRUST.md` 的转写清单）；写错时没有检查会发现。

## 没有说的

- 一次调用会不会返回，一个任务多久运行一次，多核。
- 胶水层的各项和 `boot` 自己的前提仍靠审阅，见 `TRUST.md` 的 A3。
- 上一节最后的两件事没有证明（已知缺口第 18 条）。
- `exit_reaches` 说的是 `trap` 返回时的内存。
- 决定关机以后，`Rests` 只剩“初始进程已退出”和跳板在原位，不含其他不变式。
- `unnoticed` 只说时钟中断。系统调用让出或等待之后，寄存器除了答案也不变，由 `trap` 的 `answer`、`waits`、`reads` 和 `after_others` 推出，没有另写成一条。
- `unnoticed` 里的 `pc` 清掉了最低位，因为 `sepc` 不保存这一位。CPU 模型允许用户态把 `pc` 改成任意数，没有说它是偶数，所以定理不说前后相等。真实的 hart 上这一位应当总是 0：在 sail-riscv 的源码里，`jal` 和分支的偏移量最低位固定是 0，`jalr` 清掉目标的最低位，`sret` 读 `sepc` 时也清掉它。这是读源码得出的，规范原文没有核对，也没有放进定理。
- 定理不说用户态能读到什么，所以没有保密性的结论（A11）。

## 反例

这里的反例把合约里的一句换成恒真句，失败的是 `Rounds.antt` 的引理；另有三条改的是启动前的内核对象，一条改的是定理里“一直没有轮到它”的定义。改弱合约的每一条都是“这个入口少保证一句，下一个入口的前提就证不出来”，或者“少了这一句，结论就证不出来”。能由其他子句推出的句子改弱了等于没改，所以没有列：各处的 `breaks`（审阅反例表时用 AnTT 证明过，证明不在仓库里），`trap` 的 `procs` 和 `request` 里的 `AtTrap`（独立审阅时用 AnTT 证明过，证明不在仓库里）。

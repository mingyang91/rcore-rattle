# 外部中断和串口输入报告

日期 2026-12-24。串口来字节时发中断，内核把字节收下来，等输入的线程睡着等，有了字节才醒。以前等输入的线程每次陷入都要重新问一次串口。新增 3001 号 `key_pressed`，回答有没有还没读的字节。

## 做了什么

| 部分 | 内容 |
| --- | --- |
| `kernel/src/keys.rt` | 128 字节的环：`put` 放在最后，`take` 取最早的一个。`paused` 记着：没有地方了，串口的中断还认领着 |
| `kernel/src/kernel.rt` | 新入口 `interrupt`：`serve` 认领一个中断并收下字节，再用原有的 `stir` 和 `rouse` 叫醒等到了的线程 |
| `kernel/src/syscall.rt` | 63 号读标准输入时从环里取；`listen` 在取走一个字节之后完成留着的中断；3001 号 |
| `kernel/src/sync.rt` | 等待多一种 `Key`，并进管道已有的 `ripe`、`stir`、`Stirred`、`Parked`。这几个现在以整个 `Store` 为参数，以后加等磁盘块的一种时不用再改它们的形状 |
| `kernel/src/hal.rt` | 三个方法：`heed` 让 PLIC 通知一个来源，`claim` 认领，`complete` 完成 |
| `kernel/src/space.rt` | 内核空间多映射一页，即 PLIC 认领和完成的寄存器所在的 `0x0c201000` |
| `os/src` | 陷入处理认出外部中断并调用 `interrupt`；空闲时被中断唤醒后先 `interrupt` 再 `poll`；`sie` 打开外部中断；PLIC 和串口的寄存器 |

内核态的 `sstatus.SIE` 恒为 0，所以中断只在用户态，或者在空闲时的 `wfi` 之后到达，不会打断内核。被中断打断的线程经过同一条 `trap_return` 回到用户态，跳板和它的三条相连的指令没有改。

一次中断里的次序是：认领；一个一个地读串口，放进环里，直到串口说没有了，然后完成中断。环先满时不完成，记下 `paused`。没有完成的中断不会再来，所以计算的线程照常运行，多出的字节留在串口里。下一次取走字节的读腾出了地方，由它完成中断；串口里还有字节时中断随即再来。

## 合约说什么

| 函数或子句 | 结论 |
| --- | --- |
| `interrupt` 的 `serves`（`Serves`） | 认领到 0 时什么都不变。认领到串口时，新收下的字节恰好是串口这一次给出的那些，接在原有的后面，次序不变；要么问到串口没有了并完成中断，要么环满了并让中断认领着 |
| `interrupt` 的 `wakes`（`Stirred`、`RousedTo`） | 等着的线程里条件成立的都不再等，没有成立的保持原样；当前线程和它的寄存器不变，不发生切换 |
| `interrupt` 的 `still`、`stays`、`procs` | 内存、借出的页、任务、进程表都不变；没有线程因此结束；`Procs` 保持 |
| 两次调用之间（`Attends`） | 内核只听 10 号。认领着的至多是 10 号，而且恰好在 `paused` 时；`paused` 时环是满的，所以下一次成功的读一定完成它 |
| 读标准输入（`Takes`、`Reading`） | 成功时取走最早的一个字节，写进用户内存的正是它，别的字节不变，返回 1；`paused` 时完成中断，否则不碰 PLIC。没有字节时才等，寄存器和 `pc` 不变。失败时一个字节也没有取走 |
| `key_pressed`（`Pressed`） | 有没读的字节时返回 1，没有时返回 0，不取走它 |
| 其他调用、时钟、出错、`reap`、`poll` | 环和 PLIC 都不变 |
| `Wait` 和 `Stuck`（`Hopes`） | 内核空闲，当且仅当没有线程可以运行，而有线程在等时间或等串口；都没有时才报告全体等死 |

`Rounds.antt` 里新的结论，说的都是陷入、中断和空闲的任意混合：

| 定理 | 内容 |
| --- | --- |
| `keys_carry` | 任意多步之后，开始时环里的字节接上串口给出的全部字节，等于各次读走的全部字节接上现在环里的字节。所以一个字节也不丢、不重复、不换次序，不论谁读、中间环满过几次 |
| `step_keys` | 一步之内的同一件事：成功的读取走的恰好是它写进用户内存的那个字节，别的步骤一个也不取 |
| `step_hears` | 陷入不问串口要字节，只有中断问 |
| `key_there` | `key_pressed` 的回答在这一步结束时仍然对 |
| `pause_unseen` | 被中断打断的线程，下一次回到用户态时是同一个线程，寄存器和 `pc` 与打断时相同，它的内存没有变 |
| `pause_rests` | 中断之后，下一次陷入或中断要求的一切都成立 |
| `pause_regs` | 中断不改别的线程存着的寄存器 |
| `pause_open` | 在用户态可以运行的每个状态下，中断的前提都成立，合约允许的每个结局都是一次 `Pause` |
| `interrupt_open` | 前提是平台的状态可以任取，几张表的长度是 Rust 类型的长度；加入异步磁盘之后还要求没有线程在等已经到了的块（`Awake`）。在中断的前提成立的每个状态下，都有满足 `interrupt` 全部子句的结局，给出两个。一个是认领到 0，内核不变。另一个是只有一个线程在等串口时来了一个字节：内核留着的恰好是这个字节，那个线程不再等，从 `Blocked` 变成 `Ready`，中断已经完成。所以各子句互不冲突，上面的定理说的不是空的情形 |

`Devices.antt` 和 `Pipe.antt` 里还有两条直接由合约推出的结论。`reading_waits`：读标准输入而等着的线程，确实是在一个字节也没有的时候开始等的。`none_hears`：两次调用之间还有线程在等串口时，环是空的，所以没有丢掉的叫醒。

## 跨陷入的定理：前后

原来的每一条都还在，名字没有变。`After` 是任意多步的运行，原来的一步是一次陷入或一次空闲；现在多了第三种，即一次中断（`Pause`），而且空闲的一次里先有一次中断。所以下表中写“陈述的文字不变”的，说的运行都比原来多。

| 定理 | 陈述的改动 |
| --- | --- |
| `after_rests`、`after_stored`、`after_files`、`pipe_carries`、`exit_reaches`、`after_others`、`still_there`、`waits_on`、`thread_waits`、`unnoticed`、`undisturbed`、`never_again` | 文字不变，对混合的运行成立 |
| `Rests`、`Quieted` | 多 `Attends`。它们是定理的前提，也是 `after_rests` 的结论，`boots` 从开机的状态推出它 |
| `made_again` | 推广：发出调用的可以是读标准输入，结论多一句，那次陷入没有改环里的字节 |
| `waiting_open` | 推广：等待的可以是读标准输入。多一个前提，只管这一种，即这次读合乎 `Reading` |
| `filing_open`、`killing_open` | 被说的结局多“环不变”，因为 `trap` 的 `keys` 要求它 |
| `kill_refused` | `Stirred` 换成以 `Store` 为参数的写法，原来的内容不变，另外包括等串口的线程 |
| `Poll`（空闲的一次） | 多一次 `interrupt`，在 `poll` 之前（`k1`、`h2`、`serves`），与胶水层的次序相同（A3） |
| `poll_rests` | 结论多了：先是 `interrupt` 的前提成立，再是 `poll` 的，最后 `Rests` 成立 |
| `stuck_dead`、`poll_dead` | 文字不变。用到的 `Dead` 更强：没有线程在等时间，也没有线程在等串口 |
| `boot_ready` | 多两个前提：环的初值是 `Keys::EMPTY`，开机时没有认领着的中断，也没有要通知的来源（A3、A33） |

其余定理的陈述一字未改。

## 现有合约的改动

下表由逐个比较两个提交的声明得出，基准是 `9659f33`，即合入键盘和鼠标之后的 main。没有列出的都没有改；`poll` 和跳板的全部合约，以及 HAL 已有方法的合约，文字都没有改。

| 合约 | 改动 |
| --- | --- |
| `boot` 的前提 | 多两句：没有认领着的中断，也没有要通知的来源；环是空的 |
| `boot` 的 `dev` | 多一次 `heeding … 10`：开机时让 PLIC 通知 10 号。这是设计里写明的改动 |
| `boot` 的 `served`，`trap` 和 `reap` 的 `served` | 新子句，`Attends` 保持；`boot` 的还说环不变 |
| `trap`、`reap` 的前提 | 多 `Attends`，与 main 上的 `Listening` 并列 |
| `trap` 的 `sync` | `Stirred` 以 `Store` 为参数；调用者开始等的可以是管道，也可以是串口。时钟陷入的一句仍然只是精确的 `Ticked`；末尾的 `stir` 因 `Parked` 而不改任何等待 |
| `trap` 的 `reads` | 字节取自环，不再取自串口；没有字节时线程睡着等，原来是让出处理器再试 |
| `trap` 的 `keys`、`pressed` | 新子句：不是读标准输入的陷入不改环；3001 号的回答 |
| `reap` 的 `keys` | 新子句：环不变 |
| `KernelMap` | 在键盘、鼠标和磁盘的寄存器之后，多 PLIC 的一页，可读写，不可执行，用户态不可用 |
| `Answer` | 除去 3000 号之外，再除去 3001 号，由 `pressed` 说明 |
| `Hopes`、`Judged` | 空闲的条件从“有线程在等时间”变成“有线程在等时间或串口”（`Hopeful`） |
| `Ripe`、`Stirred`、`Parked`、`Procs` | 以整个 `Store` 为参数，多 `Key` 一种 |
| `Known`、`Own`、`Queued`、`Shut`、`Move`、`Freed`、`Woken`、`NoneBegan` | 多 `Key` 一种，与等管道的同样对待：不排队，被叫醒后重新执行同一条 `ecall`（`Repeats`，原来叫 `Piped`） |
| `Io`、`Rest` | 多三项：要通知的来源、认领着的来源、依次发生的认领和完成 |
| `store.rt` 的各函数，`fork`、`exec`、`spawn`、`end_process` | 多一句：环不变 |
| `dispatch`、`read`、`listen` | 与 `trap` 的改动对应 |
| `timeless` | 由 `hopeless` 代替 |

HAL 新增的三个方法和 `dev` 里新的三项，按 PLIC 规范转写，登记在 `TRUST.md` 的 A33 到 A35。

## 与键盘和鼠标合在一起

两边改的是同一批函数。合并之后两边的合约和定理都在，只由一边改过的声明，合并后与那一边的文字相同。两边都改过的有 17 个：`Rest`、`rest`、`Io`、`KernelMap`、`kernel_map_keep`、`Answer`，`struct Store`，`boot` 的 `dev` 和前提，`trap`、`reap`、`dispatch` 的前提，以及 `Rounds.antt` 的 `Quieted`、`Rests`、`boot_ready`、`filing_open`、`killing_open`。合并后的每一个都是两边所加内容的并列，没有一句变弱。

合并才有的结论：

| 结论 | 在哪里 |
| --- | --- |
| 外部中断不碰键盘和鼠标的队列，内核记的和设备那边的都不变 | `interrupt` 的 `queues`，由 `serves_queues` 从 `Serves` 推出 |
| `Listening` 与 `Attends` 一样，经过中断、空闲和任意多步的混合之后仍然成立 | `Rests`、`Quieted`、`pause_rests`、`poll_rests`、`after_rests` |
| 在陷入、中断和空闲的任意混合里，只有 `event_get` 取走键盘和鼠标的事件 | `step_events`、`after_events`，后者多了中断的一种 |
| `event_get` 不碰串口的字节、不问串口、不认领也不完成中断；`key_pressed` 和读标准输入不碰两个设备 | `trap` 的 `keys`、`served` 与 `hears`、`deaf`；`step_hears` 多了 3000 号的一支 |
| `event_get` 的结局仍然存在，串口一侧的各句也同时满足 | `hearing_open`、`boot_ready` |

PLIC 只通知串口的 10 号源。键盘是 5 号，鼠标是 6 号，都没有开，所以它们的中断线没有作用，程序仍然自己来取事件（A32）。

## 与设计的差别

| 设计 | 这里 | 原因 |
| --- | --- | --- |
| 时钟陷入的 `sync` 改成带 `Stirred` 的形状 | 仍然只是精确的 `Ticked`；末尾的 `stir` 因 `Parked` 而不改任何等待 | 更强 |
| `interrupt` 没有说线程不会因此结束 | `stays` 里写明 | 更强，`undisturbed` 等定理要用 |
| 没有 `key_there`、`none_hears`、`pause_open`、`interrupt_open` | 加上 | 分别说明 3001 号的回答不过时、没有丢掉的叫醒、中断的前提可以满足、`interrupt` 的各子句可以同时满足 |

## 合约没有说的

- 合约只说内核问过之后得到什么。字节什么时候到、中断多久会来，由 A34、A35 和 QEMU 上的启动负责。
- 内核收下的次序就是串口给出的次序。内核不来取时，QEMU 的串口有一个字节没被取走就不再向发送的一方要下一个，所以多出的字节在那里等着。真实的 16550 在 16 字节的缓冲满了以后丢掉后来的字节（A35）。
- 几个线程同时等时，字节来了都被叫醒，先运行的取走，其余的再等。谁先得到没有保证。
- 合约只说返回之后的情况，所以总是停机的实现也满足，由 QEMU 上的启动排除。

## 反例

`mutants/devices.tsv` 有 74 条：51 条改代码，23 条改弱合约或定义。其中 8 条是接上键盘和鼠标时加的，5 条改代码，3 条改弱合约；7 条是独立审阅之后加的，3 条改代码，4 条改弱合约或定义。全表现在有 1,073 条。`mutants/kernel.tsv` 里有 20 条、`mutants/pipes.tsv` 里有 12 条照新的代码重写，前者是读的 17 条、空闲与放弃的 3 条，后者除一条外都是何时叫醒谁。坏处不变，只有一条变宽：`trap` 让等着的读跳过自己的 `ecall`，现在是让每个等着的调用都多跳一条。`kernel.tsv` 还有 7 条没有改坏处，只改了目标的名字，因为 `listen` 和 `dispatch` 的分支变了。

改代码的每一条，除了证明失败，还有违反合约的直接证据。擦除改坏的内核，在 QEMU 上启动两次：一次照原样，运行 `tests/keys.rs`；另一次在胶水层加一份按定义写的检查，不调用内核的函数，每次进出内核时核对 `Serves`、`Attends`、`Stirred`、`RousedTo`、`Takes`、`Reading`、`Pressed`、`Parked` 和 `Hopes`。后加的 8 条还在有键盘和鼠标的机器上用 `tests/input.rs` 各启动两次。没有改过的内核每次都通过。改代码的 51 条和重写的 20 条 `kernel.tsv` 里，每一条都至少在一次启动里出错：测例断言失败、停不下来、误报全体等死、内核因缺页报告后关机，或检查报出不符。例外是漏看等待表最后一项的那一条，要占满 128 个线程才看得出来，所以把擦除后的 `hopeless` 编到宿主机上直接调用：只有最后一项在等时，它答“没有人可等”。重写的 `pipes.tsv` 里 11 条改代码，用 `tests/pipes.rs` 和 `tests/crossed.rs` 同样核对过，都被发现；另一条改弱 `Ripe`，依据与原来相同，写在管道报告里。

另一种证据是把它守的那一句从合约里去掉，看写明的目标还失不失败。`devices.tsv` 的 45 条和 `kernel.tsv` 里读标准输入的 21 条这样核对过，去掉之后写明的目标都不再失败。其余 6 条的目标是循环不变式或 `boot_ready`，依据是上面的运行。

改弱的 23 条各去掉合约或定义里的一句。它们允许的错误结局，以及拦下它们的结论：

| 去掉的是什么 | 允许的错误结局 | 由什么拦下 |
| --- | --- | --- |
| `interrupt` 的 `serves` | 字节收下以后不见了 | `kept` |
| `interrupt` 之后的 `Attends` | 环满而没有记下 `paused`，中断永远没有人完成 | `pause_rests` |
| `Stirred` | 来了字节，等着的线程仍然等着 | `waits_on` |
| `RousedTo` | 中断之后换了一个线程运行 | `kept` |
| 内存不变 | 中断改了用户内存 | `kept` |
| 不是系统调用的陷入不改环 | 时钟陷入丢掉没读的字节 | `step_keys` |
| 别的调用不改环 | `key_pressed` 取走字节 | `step_keys` |
| `Pressed` | `key_pressed` 总是答 0 | `key_there` |
| `reap` 的 `keys` | `reap` 丢掉没读的字节 | `step_keys` |
| `boot` 的 `served` | 开机时环里已经有 5 个没有人送来的字节 | `boots` |
| `trap` 的 `served` | 读走一个字节之后 `first` 是 128，下一次读越界，内核停机 | `reap_ready` |
| `Serves` 里字节的一句 | 一次中断之后，原有的字节没有了 | `serves_keys` |
| `Takes` 里取的是哪个字节 | 环里最早的是 5，读到的是 6 | `step_keys` |
| `Takes` 里写进内存的一句 | 说读到了 5，内存里是 6 | `step_keys` |
| `Takes` 里等待的一句 | 有字节时仍然等 | `reading_waits` |
| `Takes` 里失败的读不改环的一句 | 长度为 2 的读失败，而且丢掉没读的字节 | `step_keys` |
| `Eased` 里没有 `paused` 时设备不变的一句 | 读走一个字节时完成一个不相干的中断 | `step_hears` |
| `Ripe` 的 `Key` | 有了字节，谁也不必叫醒 | `none_hears` |
| `Hopeful` 的 `Key` | 有人等串口时内核放弃并关机 | `poll_dead` |
| `heeding` | 说通知了 PLIC，其实没有 | `boot` 的 `served` |
| `trap` 的 `keys` 对 3000 号 | `event_get` 丢掉没读的字节 | `step_keys` |
| `trap` 的 `deaf` 对 3001 号 | `key_pressed` 取走一个按键 | `step_events` |
| `Serves` 里别的都不变的一句 | 来了字节之后，内核当作没有键盘和鼠标 | `serves_queues` |

去掉 `trap`、`reap`、`interrupt` 或 `boot` 的承诺时，表中的结局有三种依据。9 条和合并时的 3 条，由改代码的反例或同样的改动恰好造出，在 QEMU 上看得到；其中内存不变和换线程两条另写了引理。`boot` 的一条用同样的办法核对：让 `boot` 留下 5 个字节，`tests/keys.rs` 的第一个断言就失败。`trap` 的一条是引理：`first` 为 128 时 `Takes` 的每一句都可以成立，而 `Attends` 不成立；把 128 换成 127，同一份证明被拒绝。改 `Devices.antt`、`Pipe.antt`、`Waiting.antt` 和 `Console.antt` 里定义的其余 9 条各写一个引理，说表中的结局满足它。同一份证明在原来的定义上被拒绝，在改弱的定义上通过。

有两种“少说一句”没有列为反例，因为它们可以由别的子句推出：`interrupt` 的 `procs` 由 `wakes`、`serves` 和前提里的 `Procs` 推出，`stays` 的第三句，即没有线程因此结束，由 `RousedTo` 推出。`Lib.antt` 的 `woken_procs` 和 `woken_ended` 就是这两个推导。`interrupt` 的 `queues` 也由 `serves` 推出，即 `serves_queues`。这几句仍然写在合约里，供下一次调用直接使用。

接上键盘和鼠标之前，全表 992 条在提交 `a36a3f6` 上全部运行过，都在写明的目标上失败。合并之后重跑了 320 条，也都在写明的目标上失败：`devices.tsv` 的 74 条，`input.tsv` 的 66 条，以及其余各表里目标或目标所在的函数受合并影响的 180 条。合并之后的全表由 GitHub 运行：在分支上手动启动，合入 main 时也会自动运行。

检验用的检查、脚本和引理不在仓库里。

## 运行

`scripts/run-qemu.sh` 的各次启动都通过。与串口有关的如下：

| 启动 | 核对什么 |
| --- | --- |
| `tests/keys.rs` | 由 `scripts/shell.py` 按它的提示输入。没有字节时 `key_pressed` 是 0，来了一个之后是 1，读走之后又是 0；失败的读不取走字节，也不改内存：地址无效、长度为 2、描述符不是标准输入。没有人读时送 1,000 个字节，计算的循环照常运行，之后读出的一个不少，次序不变。再在等着的时候送 1,000 个。两个进程同时读 200 个各不相同的字节，包括 0 和 128 以上的，每个恰好给其中一个，各自读到的次序是来的次序；这时别的进程也都在等，内核空闲而不关机，来了字节就继续。关掉了标准输入的进程里，主线程以外的线程读它得到 −1。子进程等着读时被 `kill`，退出码是 −9，下一个字节由父进程照常读到。同一进程里一个线程等着时，另一个照常运行：请求输入的那一行由它打印，之后它一直计算到字节被读走，而且等着的读没有动过它要写的地址 |
| `tests/input.rs`，有键盘和鼠标 | 事件还在队列里时从串口送来字节：字节一个不少，由 `key_pressed` 看得到；`event_get` 不取走字节，`key_pressed` 不取走事件 |
| `ch7b_user_shell`、`ch8b_user_shell` | 命令照旧由串口输入，输出与原来相同 |
| `tests/stuck.rs`、`tests/crossed.rs` | 没有人等时间或串口时，内核仍然报告全体等死后关机 |

内核栈用过的最大深度是 2,744 字节，接上键盘和鼠标之前是 2,752 字节，只有 `kill` 时是 2,232 字节。

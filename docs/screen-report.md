# 显存报告

日期 2026-12-25。`framebuffer`（2000 号）和 `framebuffer_flush`（2001 号）可以用了：程序在 `0xffffffffff800000` 看见 1280×800 的显存，画完之后让显示设备显示它。显示设备是 virtio-gpu（virtio 1.2，5.7），用 legacy MMIO 接口的 2D 命令。没有显示设备的机器照常启动，两个调用都返回 −1。

## 做了什么

| 部分 | 内容 |
| --- | --- |
| `kernel/src/screen.rt` | 显存是内核映像之后、分配器范围之前的 1,000 帧。`clear` 在启动时把它清零，`map` 把它映射给一个进程：可读可写，不可执行 |
| `kernel/src/queue.rt` | 显示设备的驱动：`link` 启动它并发三条命令（建资源、接上显存、接到 scanout 0），`flush` 发两条（复制、显示），`tell` 发一条命令并等到它做完 |
| `kernel/src/kernel.rt` | `boot` 留出显存、启动显示设备；2000 号像 `fork` 一样留下请求，`reap` 完成它（`show`），因为映射要改页表，而 `trap` 里正借着 TrapContext 页 |
| `kernel/src/syscall.rt`、`space.rt`、`frame.rt` | 两个调用号；内核的地址空间多映射一页寄存器；`left` 数空闲的帧，`first` 是分配器的第一帧 |
| `os/src/platform.rs` | 第三页共享内存 |

一条命令是一个请求，两个描述符：前一个是命令，后一个是 24 字节的应答。内核一次只发一条，轮询到应答为止。

## 合约说什么

| 结论 | 合约 |
| --- | --- |
| `framebuffer` 成功时，调用它的进程恰好看见显存的 1,000 帧，权限是读和写；这个空间的别的映射和内存、别的进程、进程表和调度都不变；重复调用什么都不变 | `perform` 和 `reap` 的 `done`（`Pictures`、`Seen`） |
| 失败时返回 −1，什么都不变，原因只有两种：没有接好的显示设备；显存还没有映射，而空闲的帧不到两张页表 | 同上（`Refused`、`PictureFails`） |
| `framebuffer_flush` 返回 0 时，设备做完了复制和显示两条命令，画面的 512,000 个字就是调用那一刻显存的内容。返回 −1 时，或者没有接好的显示设备，这时没有发命令；或者设备说两条中的某一条没有做成，合约写明是哪一条、应答是什么 | `flush`、`dispatch`、`trap` 的 `flushes`（`Flushes`） |
| 别的系统调用、时钟中断、出错、`reap` 和 `poll` 都不碰显示设备 | `trap` 的 `deaf`，`reap` 和 `poll` 的 `dev` |
| 内核自己不写显存 | `trap`、`reap`、`poll` 的 `screen`（`Aside`） |
| 启动后显存全黑，在分配器的第一帧之前 | `boot` 的 `screen` |
| 启动时设备接好了，或者说明为什么没有：哪个寄存器的值不合格，或者三条命令里哪一条没有做成、应答是什么 | `boot` 的 `display`（`Began`） |
| 命令的格式、描述符、长度和次序都符合规范，借给设备的内存在做完之前内核不碰 | `post`、`page_read`、`page_write` 的前提（`Linked`、`Postable`、`Says`） |

`Rounds.antt` 里新的结论：`step_display` 和 `after_display` 说一步和任意多步里显示设备做了什么，没有 2001 号时画面不变；`step_screen` 和 `after_screen` 说显存的内容只会被看得见它的进程改；`flushing_open` 说 `trap` 的各子句对 2001 号互不矛盾。

## 两个进程共用显存之后，隔离的结论变了什么

显存是两个活任务唯一能共同碰到的帧。下面各条的文字有的改了，有的没改而含义变了。

| 结论 | 原来 | 现在 |
| --- | --- | --- |
| 每个活任务的 `Home` | 高半区没有对用户开放的页（`HighKernel`） | 高半区对用户开放的只有显存的 1,000 页，权限是读和写，映射全部或者一页都没有（`Upper`） |
| `Inv` 里“两个活任务的空间没有共同的帧” | 说的是归空间所有的帧。用户态够得着的都在其中，所以两个任务够不着同一个字节 | 文字没改。显存不归任何空间，所以由它只能推出：两个任务都够得着的帧一定是显存的（`reached_apart`） |
| `Untouched`，用在 `trap`、`reap`、`poll`、`fork` 等的 `others` 和 `bytes` | 别的任务能访问的内存都不变 | 文字没改。映射仍然全都不变，内容不变的只有归它所有的帧；它若看得见显存，那里的内容可以被别的任务改 |
| 用户态的一次写入（`user_low`、`user_data`） | 只落在自己空间低于 2^38 的数据页 | 还可以落在显存，前提是自己的空间映射了它（`user_screen`） |
| `undisturbed`、`after_others` | 一个进程没有运行时，它的内存不变 | 文字没改，说的是低于 2^38 的地址和归它所有的帧，显存不在内。显存何时不变由 `after_screen` 说明 |
| `NoLeak` 与“新进程看不到旧进程的内容” | 每一帧都有主，分配器给出的帧先清零 | 说的仍是分配器的帧。显存只在启动时清零，下一个映射它的进程看得见上一个画的内容 |
| `Forked`、`Loaded` | 新空间的高半区只有内核的两页 | 不变，所以 `fork` 的子进程和 `exec`、`spawn` 的新程序看不见显存 |

`sail/` 的定理陈述没有改。

## 现有合约的改动

下表由逐个比较两个提交的声明得出，基准是 `9659f33`，即合入键盘和鼠标之后的 main。`Rounds.antt` 单独比较。`fs`、跳板的指令表和 HAL 里从 `page_base` 到 `done` 之外的方法，合约都没有改。

| 合约 | 改动 |
| --- | --- |
| `Home` | `HighKernel` 换成 `Upper` |
| `KernelMap` | 寄存器从两页变成三页 |
| `Io` | 多字段 `panel`；`Rest`（`Blocks.antt`）随之多一项 |
| `Queue` | 多字段 `since`：上一次发请求时 `writes` 的值 |
| `waking`、`Woken`、`Onward`、`Amiss`、`Missing` | 设备种类从常数 18 变成参数，显示设备是 16 |
| `Linked` | 两个描述符的请求，两段内存互不重叠（变强） |
| HAL 的 `page_base`、`queue_register`、`set_queue_register`、`page_read`、`page_write`、`post`、`done` | 设备从两个变成三个；`post` 对显示设备另外要求没有在途的命令、应答至少 24 字节、内容是五条命令之一；`post` 和 `done` 说自己不写内存（`writes`）；`done` 说显示设备做了什么 |
| `Later`、`Asked`、`Answer`、`Performed` | 多 2000 号和请求 `Screen` |
| `Shows` | 除去 2001 号，由 `flushes` 说明 |
| `Touch`、`Local`、`Fresh`、`Writes` | “已分配的帧不变”扩大为“除了空闲的帧都不变”（`Held`），显存因此在内（变强）；用户态的一步改用 `Confined` 和 `Draws` |
| `boot` 的前提 | 三个设备都没有启动过；多 `Dark` |
| `boot` 的 `dev`、`inputs`、`pool` | `dev` 除去 `panel`，由 `display` 说明；`inputs` 带设备种类；`pool` 的范围从显存之后开始，少 1,000 帧 |
| `trap` 和 `reap` 的前提 | 多 `Painted`；`reap` 还要求分配器的第一帧不小于 1,000 |
| `trap`、`dispatch` 的 `deaf` | 原来：陷入不是 3000 号时，队列的记录和三个设备的队列都不变。现在：不是 3000 号时，键盘和鼠标的不变；也不是 2001 号时，全都不变，画面也不变 |
| `reap` 的 `dev`，`perform` 的前提和 `dev` | 请求 `Screen` 不碰设备 |
| `read`、`write` 的 `queues` | 多说画面不变 |
| `page_table::map` | 新子句 `counted` 说恰好用几帧、为什么失败；`map_top` 和 `map_mid` 的 `used` 由它代替 |
| `trap`、`reap` 的 `painted`、`screen`，`trap` 的 `flushes`，`poll` 的 `screen`，`boot` 的 `screen`、`painted`、`display`，`dispatch` 的 `painted`、`flushes` | 新子句 |

改弱的陈述有两条，都在 `Rounds.antt`，对键盘和鼠标说的不变：

| 定理 | 原来的结论 | 现在的结论 | 由哪条新结论补上 |
| --- | --- | --- | --- |
| `step_events` | 陷入不是 3000 号时，`(I.dev y.h2).queues ≡ (I.dev h).queues` | 陷入不是 3000 号时，`(q : ℕ) → q < 2 → (I.dev y.h2).queues q ≡ (I.dev h).queues q` | `step_display`：是 2001 号时显示设备做了什么，不是时它不变 |
| `after_events` | 没有 3000 号时，`(I.dev h).queues ≡ (I.dev h0).queues` | 没有 3000 号时，`(q : ℕ) → q < 2 → (I.dev h).queues q ≡ (I.dev h0).queues q` | `after_display`：没有 2001 号时显示设备不变 |

`Rounds.antt` 的其余改动：`Rests` 多 `Painted` 和“分配器的第一帧不小于 1,000”；`Turned` 多 `screen`；`reap_ready` 多后一个前提；`boot_ready` 的前提说三个设备，结论多 `Dark`；`hearing_open` 多一个前提：内核关于显示设备的记录不变。

## 与设计的差别

| 设计 | 这里 | 原因 |
| --- | --- | --- |
| `flush` 的两条命令带 FENCE | 五条都带 | 启动时的三条也要等做完才算 |
| `done` 说应答 OK 时设备做了什么 | 只在内核从发出命令起没有写过内存时才说（`writes`、`since`） | 设备在应答之前随时可以读显存。中途写过内存，即使又改回原样，复制到的也可能是中间的内容 |
| 错误应答记在 `panel.failed` | `panel.told` 记下每条命令和它的应答；`Began` 和 `Flushes` 说明是哪一条、应答是什么 | 否则“启动失败”不说明原因，也看不出多发或少发了命令 |
| 内核不写显存写成“显存不变” | 分配器范围之外的内存都不变（`Aside`） | 更强，证明也更短 |
| 显示设备的状态放在一个字段里 | `linked` 和 `turn` 两个字段 | 2001 号只改 `turn` |
| `step_events`、`after_events` 不变 | 限于键盘和鼠标 | 2001 号要用第三个队列 |
| 没有 `step_display`、`after_display`、`step_screen`、`after_screen`、`flushing_open` | 加上 | 说明画面和显存何时不变，以及各子句互不矛盾 |
| `Linked` 不说两段内存的关系 | 互不重叠 | 设备可以随时写应答的内存（2.7.5.1 只禁止写只读的缓冲区），重叠时命令可能被改写 |

## 合约没有说的

- 设备一直不应答时，`framebuffer_flush` 不返回，别的进程也不再运行；启动时也是这样。规范没有规定多久应答。
- 内核不查询显示器的大小，固定用 1280×800。规范说驱动应当查询（5.7.5，SHOULD）。
- 刷新之前画面可能已经变了：合约只说返回 0 那一刻的画面。
- 刷新失败之后画面是什么，合约不说。
- 显存里每个像素的第四个字节不影响画面，这是格式 B8G8R8A8 与 scanout 的事，合约不说颜色。
- 两个进程同时画时内容怎样交错由调度决定。

`reached_apart` 是写在 `Trampoline.antt` 里的一条最终结论，没有别的定理引用它。

## 信任

新增 A40 到 A42，见 `TRUST.md`；A33 到 A39 留给外部中断。A40 是命令的格式，A41 是设备做完才应答、应答 OK 就是做完了，A42 是设备何时读显存。每条写明 virtio 1.2 的章节，并区分 MUST、SHOULD 和 MAY。同时改了 A3、A4、A8、A26 和 A31。


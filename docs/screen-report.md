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
| 别的系统调用、时钟中断、外部中断、出错、`reap` 和 `poll` 都不碰显示设备 | `trap` 的 `deaf`，`interrupt` 的 `queues`，`reap` 和 `poll` 的 `dev` |
| 内核自己不写显存 | `trap`、`reap`、`poll` 的 `screen`（`Aside`），`interrupt` 的 `still` |
| 启动后显存全黑，在分配器的第一帧之前 | `boot` 的 `screen` |
| 启动时设备接好了，或者说明为什么没有：哪个寄存器的值不合格，或者三条命令里哪一条没有做成、应答是什么 | `boot` 的 `display`（`Began`） |
| 命令的格式、描述符、长度和次序都符合规范，借给设备的内存在做完之前内核不碰 | `post`、`page_read`、`page_write` 的前提（`Linked`、`Postable`、`Says`） |

`Rounds.antt` 里新的结论：`step_display` 和 `after_display` 说一步和任意多步里显示设备做了什么，没有 2001 号时画面不变；`step_screen`、`pause_screen` 和 `after_screen` 说显存的内容只会被看得见它的进程改；`flushing_open` 说 `trap` 的各子句对 2001 号互不矛盾。

## 两个进程共用显存之后，隔离的结论变了什么

显存是两个活任务唯一能共同碰到的帧。下面各条的文字有的改了，有的没改而含义变了。

| 结论 | 原来 | 现在 |
| --- | --- | --- |
| 每个活任务的 `Home` | 高半区没有对用户开放的页（`HighKernel`） | 高半区对用户开放的只有显存的 1,000 页，权限是读和写，映射全部或者一页都没有（`Upper`） |
| `Inv` 里“两个活任务的空间没有共同的帧” | 说的是归空间所有的帧。用户态够得着的都在其中，所以两个任务够不着同一个字节 | 文字没改。显存不归任何空间，所以由它只能推出：两个任务都够得着的帧一定是显存的（`reached_apart`） |
| `Untouched`，用在 `trap`、`reap`、`poll`、`fork` 等的 `others` 和 `bytes` | 别的任务能访问的内存都不变 | 文字没改。映射仍然全都不变，内容不变的只有归它所有的帧；它若看得见显存，那里的内容可以被别的任务改 |
| 用户态的一次写入（`user_low`、`user_data`） | 只落在自己空间低于 2^38 的数据页 | 还可以落在显存，前提是自己的空间映射了它（`user_reaches`；反面是 `user_screen`：没有映射时，显存不变） |
| `undisturbed`、`after_others` | 一个进程没有运行时，它的内存不变 | 文字没改，说的是低于 2^38 的地址和归它所有的帧，显存不在内。显存何时不变由 `after_screen` 说明 |
| `NoLeak` 与“新进程看不到旧进程的内容” | 每一帧都有主，分配器给出的帧先清零 | 说的仍是分配器的帧。显存只在启动时清零，下一个映射它的进程看得见上一个画的内容 |
| `Forked`、`Loaded` | 新空间的高半区只有内核的两页 | 不变，所以 `fork` 的子进程和 `exec`、`spawn` 的新程序看不见显存 |

`sail/` 的定理陈述没有改。

## 现有合约的改动

下表由逐个比较两个提交的声明得出，基准是 `ec37121`，即合入外部中断和串口输入之后的 main。`Rounds.antt` 单独比较。`fs`、跳板的指令表和 HAL 里从 `page_base` 到 `done` 之外的方法，合约都没有改。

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
| `read`、`write`、`interrupt` 的 `queues` | 多说画面不变（变强） |
| `page_table::map` | 新子句 `counted` 说恰好用几帧、为什么失败；`map_top` 和 `map_mid` 的 `used` 由它代替 |
| `trap`、`reap` 的 `painted`、`screen`，`trap` 的 `flushes`，`poll` 的 `screen`，`boot` 的 `screen`、`painted`、`display`，`dispatch` 的 `painted`、`flushes` | 新子句 |

改弱的陈述有两条，都在 `Rounds.antt`，对键盘和鼠标说的不变：

| 定理 | 原来的结论 | 现在的结论 | 由哪条新结论补上 |
| --- | --- | --- | --- |
| `step_events` | 陷入不是 3000 号时，`(I.dev y.h2).queues ≡ (I.dev h).queues` | 陷入不是 3000 号时，`(q : ℕ) → q < 2 → (I.dev y.h2).queues q ≡ (I.dev h).queues q` | `step_display`：是 2001 号时显示设备做了什么，不是时它不变 |
| `after_events` | 没有 3000 号时，`(I.dev h).queues ≡ (I.dev h0).queues` | 没有 3000 号时，`(q : ℕ) → q < 2 → (I.dev h).queues q ≡ (I.dev h0).queues q` | `after_display`：没有 2001 号时显示设备不变 |

### `reap` 的前提 `1000 ≤ k.old.frames.base`

设计没有列这一条。显存的第一帧写成 `base - 1000`，自然数的减法在 `base` 小于 1,000 时得 0，那时映射的 1,000 帧会与分配器的帧重叠，所以 `reap` 要求它。

- **从哪里来**：`boot` 的 `screen` 一条说 `k.new.frames.base ≡ (m.ekernel + 4095) / 4096 + 1000`。这一句不带条件：`ekernel` 的上下界是 `pool` 的前提，`screen` 没有。没有空闲的帧时 `boot` 停机，不返回，所以返回时这一句总成立。`Rounds.antt` 的 `boots` 只用它推出 `Rests` 里的 `1000 ≤ k.frames.base`。
- **用到的条件**：只有 `boot` 自己的前提（`BootNeeds`），由 A3 的第一句登记，即 `KERNEL` 的初值是 `Kernel::EMPTY`、`boot` 只调一次、没有借出的页、`UserMode`、设备都没有启动过。`boots` 的另一个前提 `Laid` 说跳板在哪里，与这一句无关。胶水层不用为它多保证什么。
- **怎样保持**：`trap`、`reap` 和 `poll` 的 `pool` 说 `base` 不变，`step_rests` 和 `poll_rests` 把它带到以后每一次 `reap`；`interrupt` 的 `still` 说空闲帧的表不变，`pause_rests` 用它；`reap_ready` 用它满足前提。
- **反例**：`boot` 让分配器从映像之后立即开始，在 `kernel-boot-returns-clause-screen` 失败。

`Rounds.antt` 的其余改动：`Rests` 多 `Painted` 和“分配器的第一帧不小于 1,000”，所以 `after_rests`、`pause_rests` 和 `poll_rests` 的结论也多这两句；`Turned` 多 `screen`；`Kept` 多“画面不变”；`reap_ready` 多后一个前提；`boot_ready` 的前提说三个设备，结论多 `Dark`；`hearing_open` 多一个前提：内核关于显示设备的记录不变。

## 与外部中断合在一起

两边改的是同一批函数。合并之后，3,301 个声明里只由一边改过的，除两个以外都与那一边的文字相同；这两个是有意加强的 `interrupt` 的 `queues` 和 `serves_queues`。两边都改过的合约有九个：`Io`、`rest`、`KernelMap`、`Answer`，`boot` 的 `dev` 和前提，`trap`、`reap`、`dispatch` 的前提。合并后的每一个都是两边所加内容的并列，没有一句变弱。`Rounds.antt` 里两边都改过陈述的是 `Rests` 和 `boot_ready`，也是并列。

合并才有的结论：

| 结论 | 在哪里 |
| --- | --- |
| 外部中断不碰显示设备：内核记的、设备那边的队列和画面都不变 | `interrupt` 的 `queues`，由 `serves_queues` 从 `Serves` 推出 |
| 外部中断不写显存 | `interrupt` 的 `still` 已经说内存都不变 |
| `Painted` 和 `1000 ≤ k.frames.base` 经过中断、空闲和任意多步的混合之后仍然成立 | `Rests`、`pause_rests`、`poll_rests`、`after_rests` |
| 被外部中断结束的一段用户态运行里，显存的一个字节变了，那个进程就看得见显存 | `pause_screen`；`after_screen` 多了中断的一种 |
| 在陷入、中断和空闲的任意混合里，没有 2001 号时画面不变 | `after_display` 多了中断的一种 |
| `framebuffer` 和 `framebuffer_flush` 不碰还没有读的串口字节；`key_pressed` 和读标准输入不碰显示设备 | `trap` 的 `keys`、`deaf`、`flushes`，`perform` 和 `reap` 的 `keys`；`step_hears` 多了 2001 号的一支 |

PLIC 只通知串口的 10 号源。显示设备是 7 号，没有开，内核仍然轮询它（A32）。`framebuffer_flush` 等设备时在内核态，外部中断不会到达，这时来的字节留在串口里，回到用户态之后才收下。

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

## 与参考内核的差别

参考内核是官方 rCore-Tutorial-v3 的 ch9，提交 `209476f27359`，它用的驱动是 `virtio-drivers`，提交 `4ee80e5`。下表只读过源码，没有运行。

| 行为 | 参考内核 | 这里 | 读了哪个文件 |
| --- | --- | --- | --- |
| `framebuffer` 返回的地址 | `0x10000000`，是正数 | `0xffffffffff800000`，按 `isize` 读是负数（−8388608）。只有 −1 表示失败，“小于 0 就是失败”的判断会把成功当成失败 | `os/src/syscall/gui.rs` |
| 第二次调用 `framebuffer` | 再映射同一段地址，断言失败，内核 panic | 返回同一个地址，什么都不变 | `os/src/syscall/gui.rs`、`os/src/mm/memory_set.rs` 的 `push`、`os/src/mm/page_table.rs` 的 `map` |
| `fork` 的子进程 | 继承映射，看见同一批帧 | 看不见显存，要自己再调用 | `os/src/task/process.rs`、`os/src/mm/memory_set.rs` 的 `from_existed_user`、`from_another` 和 `map_one` |
| 没有显示设备 | 启动时就 panic：`rust_main` 初始化显示设备，空槽的队列长度读出 0，驱动返回错误，`unwrap` 失败 | 照常启动，两个调用都返回 −1 | `os/src/main.rs`、`os/src/drivers/gpu/mod.rs`、驱动的 `src/queue.rs` |
| `framebuffer_flush` 的返回值 | 只返回 0；设备的应答不是 OK_NODATA 时 panic | 设备说没有做成时返回 −1 | `os/src/syscall/gui.rs`、`os/src/drivers/gpu/mod.rs`、驱动的 `src/gpu.rs` |
| 显存的地址作 `read`、`write` 等调用的缓冲区 | 可以，按页表翻译 | 拒绝，返回 −1。`tests/screen.rs` 核对了十种调用 | `os/src/syscall/fs.rs`、`os/src/mm/page_table.rs` 的 `translated_byte_buffer` |
| 分辨率 | 向设备查询 | 固定 1280×800，与官方用户库的常量相同 | 驱动的 `src/gpu.rs`、`user/src/io.rs` |
| 鼠标光标 | 启动时设置光标的图像 | 不用光标队列 | `os/src/drivers/gpu/mod.rs` |
| 命令的 FENCE | 不带 | 五条都带 | 驱动的 `src/gpu.rs` |

官方用户库的 `Display::new` 不检查返回值，直接把它当作地址（`user/src/io.rs`）。所以有显示设备时，这样的程序在两边都能画；没有时，这里返回的 −1 会被当作地址，一画就被内核结束。

## 合约没有说的

- 设备一直不应答时，`framebuffer_flush` 不返回，别的进程也不再运行；启动时也是这样。规范没有规定多久应答。
- 内核不查询显示器的大小，固定用 1280×800。规范说驱动应当查询（5.7.5，SHOULD）。
- 刷新之前画面可能已经变了：合约只说返回 0 那一刻的画面。
- 刷新失败之后画面是什么，合约不说。
- 显存里每个像素的第四个字节不影响画面，这是格式 B8G8R8A8 与 scanout 的事，合约不说颜色。
- 两个进程同时画时内容怎样交错由调度决定。

`reached_apart` 是写在 `Trampoline.antt` 里的一条最终结论，没有别的定理引用它。

## 信任

新增 A40 到 A42，见 `TRUST.md`；A33 到 A39 留给外部中断。A40 是命令的格式，A41 是设备做完才应答、应答 OK 就是做完了，A42 是设备何时读显存。每条写明 virtio 1.2 的章节，并区分 MUST、SHOULD 和 MAY。同时改了 A3、A4、A8、A26、A29、A31 和 A32。

规范和 QEMU 的实测分开写：5.7（显示设备）和 5.8（输入设备）都没有 Legacy Interface 小节，7.4 的清单里也没有，所以这两种设备在 legacy 接口下按各自的格式工作，依据是 QEMU 上的启动，不是规范。A29 和 A40 都写明了这一点。

命令的字节对着 virtio 1.2 的原文（OASIS 的 csd01）逐个字段核对过：5.7.6.7 的类型编号、24 字节的头和 FENCE，5.7.6.8 的五个结构体的字段、次序、宽度和填充，格式 1 是 B8G8R8A8，应答的 OK_NODATA 是 0x1100。`phrase` 和 `queue.rt` 的常量与它们相同。

## 反例

`mutants/screen.tsv` 有 86 条：66 条改代码，20 条改弱合约。其中 10 条是接上外部中断时加的，6 条改代码，4 条改弱合约；2 条是独立审阅之后加的，都改代码。全部 86 条在 8 核的机器上一共用 392 秒，其中 87 秒是原来的证明和缓存。旧表里的反例只改了五条，因为代码换了写法，坏处不变：`mutants/input.tsv` 四条，`mutants/kernel.tsv` 一条。全表现在有 1,159 条。改代码的每一条都有违反合约的直接证据，取得的程序和引理不在仓库里。

- **运行**：擦除改坏的内核，在四种机器上启动 `tests/screen.rs`。没有改过的内核每次都通过，66 条里有 56 条至少在一种机器上不通过。第一次运行时有三条看不出来：`getpid` 顺带刷新，内核等中断时把显存最后一页涂黑，`exec` 之后的新程序直接看得见显存。测例因此加了三步，三条现在都看得出来。接上外部中断时加的六条也都看得出来。三条由已有的步骤看出，因为脚本打的字就引起外部中断：外部中断顺带刷新，把显存最后一页涂黑，或者使内核从此不用显示设备。另外三条由这次新加的一步看出：`framebuffer_flush` 或 `framebuffer` 丢掉还没有读的字节，`key_pressed` 顺带刷新。审阅之后加的一条，只看一次就读应答，也看得出来：启动时读到的不是应答，内核从此不用显示设备。
- **引理**：其余十条在 QEMU 上看不出来，用 AnTT 引理证明，每条都有没改坏时成立的对照。应答只留 8 字节；应答与命令重叠；命令借出之后再写它；命令发出之后改一处内存又改回来（此时 `Did` 允许任何像素）；不带 FENCE（没有一条命令的字节是这样）；上一条命令还没有做完就发下一条；还有四条的命令或应答不是 `Flushes` 允许的那两条：复制两次，先显示后复制，显示没有做成也返回 0，整个做两遍。QEMU 的 2D 设备在应答之前就做完命令，截屏时又会重新读资源，所以这几条在它上面没有可见的差别。
- **审阅之后加的两条**：它们改坏的是命令的先后，原来的表里没有等价的。一、`tell` 把每条命令发两遍，第二遍用另外两个描述符和另一段内存，在第一遍做完之前就发出。引理说第一次 `post` 之后 `turn ≡ popped` 不可能成立；对照的引理说 `post` 的前提里其余各句对第二遍都成立，所以拒绝它的只是“一次一条”这一句。二、`tell` 只看一次 `done`，不管有没有做完都读应答。引理说没有看到做完时，应答还借给设备，`page_read` 的前提不成立；对照的引理说看到做完之后它就不再借出。
- **去掉所守的那句**：守 HAL 前提的十一条里，除去审阅之后加的两条，对其余九条去掉 `post` 前提里 `Postable`、应答长度和 `Says` 那几句，以及 `page_write` 前提里 `Kept` 那一句，手写的答案相应改掉，不加反例时全部通过，加上反例后写明的目标不再失败。

两个描述符的请求（`Linked` 的后一支）由其中六条守着：没有第二个描述符，指向错的描述符，命令标成可写，应答没有标成可写，两段重叠，长度只有命令的头。

改弱合约的 20 条：`Painted` 不说显存从哪里开始；命令可以动键盘和鼠标的队列；`done` 不说显示设备做了什么，或者允许键盘改画面；`trap` 的 `deaf` 不说画面不变；`trap`、`reap`、`poll` 不说显存不变；`trap`、`reap` 不保持 `Painted`；`link` 不说为什么没有接好；`left` 可以多数或少数；`map` 不说为什么失败，或者不说成功时映射了什么；`clear` 不说清零；`interrupt` 不说画面不变；`trap` 不说 `framebuffer_flush` 不碰没有读的字节，或者不说 `key_pressed` 不碰显示设备；`Serves` 允许环满时画面改变。

`boot` 的 `display`、`boot` 的 `screen` 里全黑的一句、`Flushes` 和 `Began` 的内容，以及 `Performed` 里 2000 号的一句是最外层的结论，没有别的定理引用它们的内容，所以改弱它们没有反例守着。守着它们的是改代码的反例。

## 运行

`tests/screen.rs` 作初始进程启动四次，`scripts/screen.py` 逐行告诉它做什么，每一步之后用 QMP 的 `screendump` 截屏，与脚本自己算出的图逐像素比较。`framebuffer_flush` 返回时画面已经定了，程序在这之后才打印一行，所以脚本不靠睡眠等待。不相同时脚本说明是哪一步、错了几个像素、第一个错的在哪里、期望什么、得到什么。内核启动之前，脚本往显存的帧里装进非零的内容，所以清零这一步也核对到了。

| 机器 | 核对什么 |
| --- | --- |
| 有显示设备、键盘和鼠标 | 启动后全黑；画一幅图并刷新后截屏相同，图里有三角形，周围每个像素颜色不同；画了没有刷新时画面不变，中间打印、`getpid` 和睡眠也不变，刷新后才变；别的进程看得见并改写显存；10 种系统调用拒绝显存的地址，之后 `read`、`fstat` 和 `pipe` 用普通内存照常；最后一个像素可以读，前后各一页访问就被结束，跳进显存执行也被结束；`fork` 的子进程和 `exec` 的新程序看不见显存；24 个进程映射之后以四种方式结束，空闲的帧数回到原值；恰好用两帧，剩 0 帧和 1 帧时返回 −1，剩 2 帧时成功；刷新之后键盘的事件还在；串口来了四个字节，画面不变，`key_pressed` 答 1，再次调用 `framebuffer` 和刷新之后它们都还在，依次读到的就是它们 |
| 三个设备都没有 | 两个调用都返回 −1，访问那个地址被结束，空闲的帧数不变 |
| 显示设备的槽里是 virtio 随机数设备 | 同上 |
| 显示设备的内存只有 1 MiB，建资源失败 | 同上 |


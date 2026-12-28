# 信号报告之三：从送达到 sigreturn，跨多次陷入

日期 2026-12-28。这一段只加定理，不改代码和合约。定理在 `kernel/proofs/Rounds.antt`，引用的是 Rattle 从 `kernel.rt` 生成的合约。处理函数本身见 `docs/handlers-report.md`，一步、假设和 `After` 见 `docs/rounds-report.md`。

## 结论

主线程被处理函数打断之后，内核替它保存 32 个寄存器和 `pc`。处理函数可以陷入任意多次，别的线程可以在中间运行任意多次。主线程调用 `sigreturn` 的那次陷入返回时，32 个寄存器（包括 a0）和 `pc` 都与被打断时相同。

| 定理 | 内容 |
| --- | --- |
| `diverted` | 主线程坐上进程的位子时，如果有信号等着处理函数、又没有在运行处理函数，它就在编号最小的那个的处理函数开头：a0 是编号，`pc` 是登记的地址，其余寄存器不变，内核保存着原来的 32 个寄存器和 `pc`。没有送达时，或者没有信号在等，或者已经在运行处理函数 |
| `kept_aside` | 任意多步里，只要主线程没有调用 `sigreturn`，进程没有调用 `exec`，也还活着，主线程就还在同一个处理函数里，内核保存的寄存器和 `pc` 一个都没有变 |
| `handled` | 接着主线程调用 `sigreturn`：陷入返回的 32 个寄存器和 `pc` 就是保存的那些，这时不算在运行处理函数，接着运行的还是它。这一步结束时它将以这些寄存器和 `pc` 往下走，或者先进入下一个信号的处理函数，由内核再次保存同样的寄存器和 `pc` |
| `detour` | 处理函数可以一个接一个，各自返回。只要主线程在这些步里只运行处理函数，它在处理函数之外要接着用的寄存器和 `pc` 就始终不变 |
| `comes_back` | 合起来从 hart 的角度说：时钟中断打断了主线程，此后它运行了任意多个处理函数，别的线程也运行过任意多次。它下一次在处理函数之外开始运行时，x1 到 x31 与中断那一刻相同，`pc` 是那一刻的 `pc` 清掉最低位 |
| `self_signal` | 主线程给自己的进程发一个登记了、没有屏蔽的信号，又没有编号更小的信号在等，那么这一步结束时它已经在处理函数的开头。内核保存的是 `kill` 返回之后的现场：a0 是 0，`pc` 在 `ecall` 的后一条。课程的 `ch7b_sig_simple` 依赖的就是这一点 |
| `signals_apart` | 别的进程走一步，不影响这个进程的信号。陷入只在它是给这个进程的 `kill` 时，让它多一个待处理的信号；陷入之后只在接着运行的是这个进程时，让它的主线程进入处理函数 |

`handled` 的原文，其中 `Handles k0.signals j s l pc` 说进程 j 正在运行信号 s 的处理函数，内核替主线程保存着寄存器 l 和 `pc`：

```
pub handled : (k0 : kernel-Kernel) (h0 : H) (next0 : sched-Next) (n : ℕ) (k k' : kernel-Kernel) (h h' : H) (next : sched-Next) (i j s p q pc : ℕ) (x : ℕ → ℕ) (l : List ℕ) →
    Rests h0 k0 next0 → Handles k0.signals j s l pc → ((r : ℕ) → r < 32 → get_elem? l r ≡ Some (x r)) → j < 128 →
    (run : After k0 h0 next0 n k h (Run i)) → Unreturned j run → Holds k'.family j Alive p q → p < k0.family.next_pid →
    (y : Step k h k' h' next) → k.sched.thread ≡ j → y.cause ≡ UserEcall → get_elem? y.ctx.x 17 ≡ Some 139 →
    ((r : ℕ) → r < 32 → get_elem? y.ctx'.x r ≡ Some (x r)) × (y.ctx'.sepc ≡ pc) × Calm y.k1.signals j × Interrupted (I.mem h') k' j x pc
    × (length k.sched.pass ≡ 192 → next ≡ Run j)
```

起点的 `Handles` 由送达给出：`thread_waits` 说主线程等待之后或者原样接着运行，或者正要进入处理函数，后一种情形里的 `Diverts` 含有 `Handles` 和逐项相等的寄存器。`comes_back` 就是这样从中断开始、不用这个前提的。

## 证明怎样接起来

`trap_signs` 把 `trap` 的合约反过来读：一次陷入或者不改信号的表，或者是四种调用之一，即记下一个信号的 `kill`，以及进程自己的 `sigprocmask`、`sigaction` 和 `sigreturn`。这四种里只有主线程自己的 `sigreturn` 碰得到它的现场（`trap_turns`）。`reap_apart` 对 `reap` 做同样的事：新进程用的是空闲的一项，`exec` 只清自己进程的，送达只发生在没有运行处理函数的时候。没有线程运行时的 `poll` 和用户态里的外部中断各有一条现成的引理。

`Interrupted` 是归纳用的不变式，它说主线程在处理函数之外要接着用的寄存器和 `pc` 在哪里。不在处理函数里时，它们在进程的 TrapContext 页或内核的线程表里；在处理函数里时，它们在信号的表里。送达把它们从前一处搬到后一处，`sigreturn` 搬回来，其余的步都不动它们。

## 前提

- **进程还活着。** 结束时活着的进程带着原来的 pid，所以中间一直活着。处理函数调用 `exit`、出错或者被 `kill` 结束时，没有现场要恢复；表里那一项以后归了别的进程，pid 也不同，定理不会把两者混在一起。
- **进程没有调用 `exec`。** `exec_forgets` 补上这一步：`exec` 失败时信号的表和任务表都不变，现场仍在；成功时不再有处理函数在运行，也没有信号在等处理函数，现场随旧程序一起作废。`kept_aside` 和 `detour` 的前提按调用陈述，所以连失败的 `exec` 也排除在外；失败之后可以从 `exec_forgets` 给出的状态重新开始用它们。
- **`kept_aside` 和 `handled` 说的是第一次 `sigreturn`。** 这一段里主线程没有先调用过它；别的线程调用不受限制，它们得到 −1，什么都不改。处理函数一个接一个的情形由 `detour` 覆盖。
- **表的长度。** `self_signal` 和 `handled` 的最后一项用到 `pass` 有 192 项，`self_signal` 还用到待处理集合有 32 项，都是 Rust 类型里写的。
- hart、胶水层和合约的假设与其他跨陷入的定理相同（`docs/rounds-report.md` 的“一步”），没有新的公理，`TRUST.md` 没有新增条目。

## 屏蔽、待处理和 sigaction

| 定理 | 内容 |
| --- | --- |
| `held_on` | 进程屏蔽着又待处理的信号，在任意多步之后仍然屏蔽、仍然待处理，只要进程没有调用 `sigprocmask` 并且还活着。处理函数的进入和返回、`exec`、别的进程发来的信号都不影响 |
| `exec_forgets` | 见上一节 |
| `sigaction_done` | 信号可以登记，新地址读得到，旧地址的位置能写，那么 `sigaction` 一定登记成功。`Acts` 列出的三个失败理由因此有了用处：去掉它们，合约就允许无故失败 |

解除屏蔽由 `sigprocmask` 的合约和 `diverted` 接上：解除之后没有致命的待处理信号时，调用返回，主线程仍占着处理器，等着处理函数的信号在同一步里送达。解除后变成致命的，按原有合约在这次陷入里结束进程。

## 没有说的

- **主线程会不会再运行，处理函数会不会返回。** 定理都从“它运行了这一步”开始。主线程要等的东西一直不来、处理函数进入死循环，都与定理相容，信号也不叫醒等待的线程。
- **从陷入到用户态第一条指令之间，hart 上 x0 的值。** `handled` 说的 32 个寄存器是陷入返回的 `TrapContext`；到了 hart 上，`comes_back` 说 x1 到 x31，x0 恒为 0。
- **内存。** 处理函数和同一进程的别的线程可以改写用户内存，包括主线程的栈。定理只说寄存器和 `pc`。
- **别的陷入之后的 `comes_back`。** 它从时钟中断开始。因系统调用进入等待、醒来后先运行处理函数的情形，由 `detour` 覆盖，起点的寄存器要从那次调用的合约里取，没有另写成一条。

## 反例

`mutants/signals.tsv` 从 117 条增加到 128 条，十三个表合起来 1,423 条。新增的 11 条：

| 改坏的地方 | 条数 | 失败的目标 |
| --- | --- | --- |
| `Delivers`、`Returns`、`Acts` 不说明为什么不送达、不换回、返回 −1 | 3 | `diverted`、`handled`、`sigaction_done` |
| 送达时 `pc` 可以是任何地址 | 1 | `delivers_regs` |
| `sigreturn` 换回的寄存器或 `pc` 可以与保存的不同 | 2 | `trap_signs` |
| 任何调用都可以改信号的表 | 1 | `trap_signs` |
| `exec` 成功后仍算在运行处理函数 | 1 | `exec_forgets` |
| 定理少一个前提：主线程已经调用过 `sigreturn`，进程已经调用过 `exec`，主线程在处理函数之外运行过 | 3 | `kept_aside`、`kept_aside`、`detour` |

改坏送达和 `sigreturn` 的三条在较早的引理上就停下了：`diverted` 和 `handled` 用到的正是 `delivers_regs` 和 `trap_signs` 说的内容，检查走不到它们。

11 条各有一个由 AnTT 检查过的引理，不在仓库里：给出一个改弱后的陈述允许、原来的陈述排除的情形；对少一个前提的三条，给出去掉前提之后与合约矛盾的情形。

## 读数

基准是 `7161f81`，由 `scripts/budget.py` 得出。

| 项 | 之前 | 现在 | 增加 |
| --- | --- | --- | --- |
| 代码 | 955,360 | 970,312 | 14,952 |
| 其他 | 98,801 | 99,534 | 733 |

代码的增加全部在 `kernel/proofs/Rounds.antt`。`.rt` 文件和手写的平台垫片都没有改，擦除生成的 41 个 `.rs` 文件与基准逐字节相同。

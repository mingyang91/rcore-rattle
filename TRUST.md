# TRUST.md：可信边界

本实验的结论是"在下列前提成立时，部署的 Rust 内核满足 `.rt` 里的合约"。下列前提由主人确认或待主人确认，本身不经证明。仓库里每条公理（垫片保证的前提、AnTT 中的 `axiom`、HAL 合约）都注明它属于哪一条。

## 主人已确认的四条（2026-12-21）

T1. RISC-V 指令集符合规范，不考虑硬件缺陷。

T2. SBI 实现符合 SBI 规范，不考虑固件缺陷。

T3. rt2rs 脱注解正确，`.rt` 在 x86 上的证明代表生成的 `.rs` 在 RISC-V 上正确，这包括 rustc 和链接。`.rt` 文件写 `#![targets("x86_64-linux")]`，按 64 位 `usize` 证明；riscv64 的 `usize` 也是 64 位。rt2rs 的往返检查（`scripts/rt2rs-check.sh`）只核对生成的 `.rs` 的词法单元等于 `.rt` 去掉注解后的词法单元，它降低但不消除这一条的风险。

T4. 经审阅和修改过的汇编与胶水层正确，可以公理化。审阅由一个不看设计结论的独立审阅者逐行进行，结果附在 PR 里。

## 待主人确认（Conductor 提议）

P1. 把规范转写成 AnTT 定义和 HAL 合约这一步不在 T1、T2 之内，靠审阅保证。下面的转写清单列出每个这样的定义或合约及其出处。

P2. 社区构建的 `rattle`、`antt`、`antt-core`（`suryarajendhran/rattle-builds` 的 `rattle-3237c1496`，按 `scripts/fetch-toolchain.sh` 里固定的 SHA-256 校验），预验证标准库 `checked.tar.gz`（Bazel 以 `--define checked=take` 直接采信），以及 Rattle 与 AnTT 本身的可靠性，单列为一条。上游的威胁模型和已知漏洞见上游 `rattle/docs/THREAT_MODEL.md`。

P3. 启动栈和内核栈的深度上界算在 T4 里，由胶水层给出数字。Rattle 的合约不排除栈溢出。M0 没有启动代码，所以还没有这个数字。

## 转写清单（P1）

| 定义或合约 | 位置 | 出处 | 说明 |
| --- | --- | --- | --- |
| 日志级别的顺序 `rank` | `probes/klog/specs/Lib.antt` | rCore ch1 的 `LOG` 环境变量：ERROR、WARN、INFO、DEBUG、TRACE | 级别越详细，序号越大 |
| `hex_char`、`hex_digit` | `probes/klog/specs/Lib.antt` | ASCII 码表 | 小写十六进制，高位在前 |
| `SYS_EXIT = 93`、`SYS_YIELD = 124` | `probes/ktrap/src/lib.rt` | rCore-Tutorial 的系统调用号（沿用 Linux RISC-V 的编号） | |
| `Cause`：`UserEcall`、`SupervisorTimer` | `probes/ktrap/src/lib.rt` | RISC-V 特权规范第 4.1 节 `scause`：异常码 8（U 态 ecall），中断码 5（S 态时钟） | 由垫片从 `scause` 译出，译码属于 T4 |
| `Ecall`：`sepc` 加 4 | `probes/ktrap/specs/Lib.antt` | 特权规范 `sepc` 一节：陷入时 `sepc` 指向引起异常的指令；ECALL 是 32 位指令 | 按 `2^64` 取模 |
| `TrapContext` 只含 `a0`、`a7`、`sepc` | `probes/ktrap/src/lib.rt` | rCore ch4 的 `TrapContext` | 探针只建模两个系统调用读写的寄存器 |
| Sv39 PTE 的 V、R/W/X、PPN 位 | `probes/sv39/specs/Lib.antt` | 特权规范第 4.4 节（Sv39）与第 4.3.1 节（PTE 格式） | 不检查 U、A、D、G 位 |
| VPN 的三级下标 `index` | `probes/sv39/specs/Lib.antt` | 特权规范第 4.4 节：VPN[2]、VPN[1]、VPN[0] 各 9 位 | 输入为 27 位虚拟页号 |
| Sv39 翻译 `translate` | `probes/sv39/specs/Lib.antt` | 特权规范第 4.3.2 节的地址翻译过程 | 简化：没有大页，第 2、1 级遇到叶子即无翻译；结果取叶子 PTE 本身；只有 8 个帧，PPN 超出即无翻译 |
| `Phys`：8 个帧、每帧 512 个 PTE | `probes/sv39/src/lib.rt` | 设计中的 `PageMemory` HAL | M1 起换成 HAL 的 ghost 模型，定义保持同一份 |

## 公理与垫片前提

| 编号 | 内容 | 位置 | 属于 |
| --- | --- | --- | --- |
| A1 | 陷入时硬件把 `sstatus.SIE` 清零，内核态从不打开 S 态中断，所以 `trap` 运行期间不会再有中断陷入 | `probes/ktrap/src/lib.rt` 开头的说明 | T1（陷入时 SIE 清零是规范行为）与 T4（内核不置位 SIE） |
| A2 | 内核代码在 `trap` 运行期间不引发异常，所以 trap 不重入 | 同上 | T4（Rattle 证明无未定义行为；访问用户内存的路径从 M3 起另行证明） |
| A3 | 垫片在每次陷入时持有唯一的 `&mut Kernel` 调用 `trap`，此前已把用户寄存器存进当前任务的 TrapContext 页；`trap` 返回 `Run(n)` 后从任务 `n` 的页恢复并 `sret`，返回 `Shutdown` 后用 SRST 关机 | 同上；`trap` 的 `requires { specs.AtTrap k.old }` 是垫片在首次陷入前要建立的前提 | T4 |
| A4 | 部署代码按 `os/src/lib.rs` 组装：`#![no_std]` 加生成模块 | `os/src/lib.rs` | T4（手写胶水，待独立审阅） |

M0 没有汇编，也没有 ecall 或 CSR 胶水。手写的 Rust 胶水只有 `os/src/lib.rs`，已可审阅。

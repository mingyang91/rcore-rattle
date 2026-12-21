# AGENTS.md

本仓库是主人的个人实验：用 Rattle 验证 rCore ch4。下面的规则适用于在这里工作的所有代理和人。

## 工作原则（主人 2026-12-21 定）

这是实验，不是生产项目。不考虑任何向前兼容：不留旧接口，不加可选字段或版本过渡，不写迁移代码，不保留被替代的实现或注释掉的代码。架构变化时，直接全盘修改受影响的代码、合约和文档，让仓库任何时刻都只反映当前设计。删掉的旧代码不占预算。

## 源码与生成物

`.rt`（Rattle 的 Rust 方言加合约）是唯一源码。`tools/rt2rs` 擦除合约和 ghost，生成部署用的 `.rs`；生成物不提交、不手改。只有平台垫片（汇编、链接脚本、ecall 与 CSR 胶水）手写，它们属于 `TRUST.md` 的第四条，写完后交给独立审阅。

规格只有一份：合约用到的 AnTT 定义写在各 crate 的 `specs/` 里，引理也陈述在这同一组定义上。不另建可能与代码漂移的独立模型。

## 可信边界

见 `TRUST.md`。每条公理（Rattle 的 `requires` 中由垫片保证的前提、AnTT 中的 `axiom`、HAL 合约）都要注明它属于 `TRUST.md` 的哪一条。

## 预算

`budget.toml` 记录主人定的两个上限，CI 的 `budget` 工作流按它门禁，计量方法写在 `scripts/budget.py` 的开头。只有主人改上限。读数接近或超过上限时停下来报告读数，不要继续，也不要用其他办法让门禁通过。不得用压缩写法、合并无关代码、删类型注解、把逻辑挪进字符串或不计数的文件类型之类的手段压低读数。

## 工具链与验证

工具链固定上游 `anthropics/rattle@3237c1496`，用社区构建 `suryarajendhran/rattle-builds` 的 `rattle-3237c1496`，不自举、不自编译 rattle 或 AnTT。

1. `scripts/fetch-toolchain.sh download DIR`、`source DIR`、`install DIR` 下载、校验并安装二进制和预验证标准库（`checked.tar.gz`）。
2. `python3 -I scripts/prefetch-bazel.py DIR/upstream/rattle CACHE` 按上游锁定的哈希准备 Bazel 的下载缓存，网络慢的机器可以整体拷过去。
3. 把 `third_party/rattle` 链到 `DIR/upstream/rattle`，在 `user.bazelrc` 里写本机的 `--repository_cache`、`--repo_env=CC=...` 和并行度（这两个路径都在 `.gitignore` 里）。
4. `bazel build //probes/...` 验证全部探针。构建通过即证明通过；`.bazelrc` 固定了 `--define checked=take`。

仓库将来公开：不放密钥、本机绝对路径、主机名或 IP、账号信息，也不提交社区构建的二进制。

# 设计理由总览

这是设计的**入口页**，不是手册：`CLAUDE.md` 说"设计理由看 `docs/design.md`，模块地图看
`docs/architecture/module-layout.md`"，每个功能区另有自己的页。这里只记跨功能的原则。
**行为变化时更新这一页**（`CONTRIBUTING.md`、`AGENTS.md` 都要求）。

## 一句话

一个 Rust 二进制（edition 2024），在 crossterm 上自写整帧绘制与差分、tokio
`select!` 循环，agentic tool loop 跑在多种 wire 上；交互或 `-p` 无屏运行。程序
只有**全屏一种界面**（AGENTS.md §0.2）：`-p` 是无屏，不是第二种界面。wire 注册表见
`crates/zeroth-providers/src/wires.rs`，wire 各自的页见 `docs/providers/`。

## 分层是硬约束

纯逻辑层不知道进程、终端、provider；边界层才碰这些。具体分层与 crate 职责见
`docs/architecture/module-layout.md`、`docs/architecture/workspace-crates.md`。
`App` 是会话的纯模型，`Conversation` 是它周围的边界——见
`docs/architecture/core-host-split.md`。

## 几条贯穿全局的决定

- **零依赖优先**：文件搜索不解析 `.gitignore`（`docs/input/file-search.md`）；语法着色
  不用 `syntect`，手写前缀稳定的扫描器（`docs/ops/litemiyu-benchmark.md`）；会话 id 不
  用 uuid（`docs/architecture/multithread-core.md`）。
- **先测量再设计**：并发决策先要数字（`docs/architecture/concurrency.md`），输入延迟按
  帧优化（`docs/architecture/input-latency.md`），性能重活挪出关键路径
  （`docs/ops/performance.md`）。
- **一条提醒，不是一个消息**：项目文档、skills、代理类型合成一个 `<system-reminder>`
  （`docs/state/project-doc.md`）。
- **协议按模型选择，私有状态按路由回放**：模型行可覆盖供应商的默认 wire；
  Responses 的阶段标记跟随原条目，默认思考也请求加密状态，不把未知能力猜成
  已知档位。状态仅在同路由的回合内使用（`docs/providers/opencode.md`）。
- **README 是门面，不是手册**：机制写进 `docs/`，变化写进 `CHANGELOG.md`。
- **agent 的名字是一个常量** `zeroth::APP_NAME`；品牌标记是一张纯表
  （`docs/brand-icons.md`）。
- **TDD**：先看到失败的测试再写生产代码；`src/main.rs` + `src/tui/` 是例外，用 app 与
  smoke 验证。非平凡功能先探索、逐个问清、给 2–3 个方案、定稿、写进 `docs/`。

## 文档约定

新页由设计讨论产生，行为变化同步更新。每个新会话先读 `CLAUDE.md` 的地图与本文件，再读
目标文件开头的模块文档。`scripts/docs_audit.py` 量"代码引用了但仓库里没有"的文档——
**引用是债**，补页时以代码为准，可以写"未定义/未实现"，不写愿景当现状。

## 测试对应

非平凡改动的最小检查表在 `AGENTS.md` §2；提交前跑
`cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`。

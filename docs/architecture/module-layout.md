# 模块地图：从顶层看这个项目

这是完整地图，`CLAUDE.md`、`CONTRIBUTING.md`、`tests/api_surface.rs` 与各 `mod.rs`
都指向它。细节在各功能区自己的 `docs/` 页。

## 顶层目录

| 目录 | 职责 |
| --- | --- |
| `src/tui/` | 事件循环与 I/O 边界，每个功能区一个 `impl Session` 块（`docs/architecture/core-host-split.md`） |
| `src/stream/` | 后端缝（`ReplySource`、`StreamEvent`）与离线 demo 后端 |
| `src/cli.rs` / `src/main.rs` | 参数解析（纯）与打印/落地（边界，`docs/cli/cli.md`） |
| `crates/` | 分层的工作区 crate（`docs/architecture/workspace-crates.md`） |
| `tests/` | 集成测试，含内存闸门与 `#[ignore]` 的 live 测试 |
| `scripts/smoke/phases/` | 每个冒烟相位一个文件（`docs/ops/smoke.md`） |
| `prompts/` | 系统 prompt、内置代理定义、内置技能 |

## 四条分层

- **词汇层**：`zeroth-model`、`zeroth-state`、`zeroth-ipc`、`zeroth-kernel`——数据形状
  与协议，不碰终端/网络/文件系统。
- **纯逻辑层**：`zeroth-text`、`zeroth-app`、`zeroth-context`、`zeroth-ui`、`zeroth-fs`、
  `zeroth-web`——可单测，不知道进程、终端或 provider。
- **边界层**：`src/tui/`、`crates/zeroth-host`——进程、终端、时钟、文件、网络。
- **后端**：`src/stream/` 的 trait 与 dummy，真实 provider 在 `crates/zeroth-providers`。

## `app` 与 `ui` 的公共面

这两个从前是单文件，现在是模块树，各自的 `mod.rs` 显式列出 re-export
（`tests/api_surface.rs`）。列出来是为了可审计，但**沉默是危险的**：漏掉一个
re-export 只有调用方要那个符号时才暴露，而 `main.rs` 只用其中一部分。所以
`tests/api_surface.rs` 把旧的 `app.rs` / `ui.rs` 导出的每一样都 import 一遍——
构建本身就是检查：删掉导出、或把条目挪到别的模块却没更新门面，这个 target 就编译不过。

## 与原设计的差异

程序只有全屏一种界面（AGENTS.md §0.2）：`src/term.rs` 只有 `Screen`，整帧合成、
差分绘制、退出恢复；`-p` 用同一结构的无屏输出端。MCP 客户端在
`crates/zeroth-mcp/`（协议页 `docs/tools/mcp.md`），wire 注册表见
`crates/zeroth-providers/src/wires.rs`。读地图以代码为准。

## 测试对应

`tests/api_surface.rs`、`tests/crate_boundaries.rs`；每层的 crate 单测。

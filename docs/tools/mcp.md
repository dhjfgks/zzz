# MCP：已移除的服务器集成与残留的称呼

**现状：Zeroth 不集成 MCP 服务器。** 没有 `/mcp` 命令，也不读取项目里的 MCP
服务器配置。`crates/zeroth-app/src/app/tests/commands.rs` 的
`mcp_is_no_longer_a_command` 钉住这一点：`COMMANDS` 里没有名为 `mcp` 的项，
键入 `/mcp` 只留在输入区、不解析成命令。这一页记录的是**为什么代码里还看得到
"MCP"这个词**，免得新会话以为还有一套协议要实现。

## 读到这些词时怎么理解

- **`docs/integrations/third-party.md` 的"还没做"清单**提到一份要写的 MCP 页
  （`stdio` / HTTP 传输、`initialize` 握手、工具名前缀…）。那是**旧计划**，已作废：
  决定是不做 MCP 集成，只保留 provider 登录、`web_search` 与 `web_fetch`。那份清单
  里这一条不再是待办。
- **"MCP cell" / "MCP 工具"**（`crates/zeroth-app/src/app/mod.rs`、
  `crates/zeroth-ui/src/ui/theme/tools.rs` 的 `● … (MCP)` 头）是**历史称呼**：指一次
  并行工具批次折叠成的那个单元格。现在这种折叠对任何工具批次都一样，
  `next_batch` 计数器保证不同轮次的批次不会并进同一个单元格。名字里带 `(MCP)`
  的旧历史记录仍要能渲染，所以识别逻辑留在渲染层。
- **"项目 MCP 服务器"（评审注释）**：`crates/zeroth-app/src/app/keys.rs`、
  `app/tests/commands.rs` 里说"hooks 与项目 MCP 服务器在启动评审里询问、在
  `/hooks` 与 `/mcp` 里管理"——`MCP` 那一半已不复存在。现在启动评审只覆盖
  hooks 与项目的 `.zeroth` 层（`docs/state/config-review.md`、
  `docs/state/project-config.md`）；`/trust` 命令也已移除，hook 信任在 `/hooks` 里
  管理（`docs/tools/hooks-menu.md`）。
- **`crates/zeroth-web` 里的 `is_mcp()`**：那是**被抓取的搜索服务自己的后端形态**
  （Exa、Parallel 等用 MCP 协议对外提供搜索），Zeroth 通过 HTTP 调用它们，与
  "Zeroth 自己作为 MCP 客户端"无关。

## 工具调用仍然成立

模型的工具调用（含并行批次）与权限提示照常工作，见 `docs/tools/tools.md` 与
`docs/tools/parallel-tools.md`。这里移除的只是"接入外部 MCP 服务器"这一条。

## 测试对应

`crates/zeroth-app/src/app/tests/commands.rs` 的 `mcp_is_no_longer_a_command`。

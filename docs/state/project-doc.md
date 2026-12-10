# 项目文档（AGENTS.md）如何进入上下文

`AGENTS.md` 是项目的工作约定。启动时从项目根一路收集到当前 cwd，每份渲染成一个
`Contents of {path}` 块，放进派生上下文开头的**那一个** `<system-reminder>` 里，
紧跟系统 prompt、在会话之前。实现在 `crates/zeroth-fs/src/project_doc.rs`，
注入在 `src/tui/bootstrap.rs`，上下文组装在 `crates/zeroth-context`。

## 发现与预算

- 从根到 cwd 逐层找，总共受一个字节预算限制（默认 32 KiB）。
- 开关是 `ZEROTH_PROJECT_DOC_MAX_BYTES`；有文档记载的关闭值是 `0`。这个旋钮
  映射到字节预算，由 feature 自己持有谓词（`src/tui/config.rs`）。
- 项目文档在每一轮刷新：上下文 derivation 把它前置，Ctrl+D 视图和 token 估算
  从第一帧就带着它（`src/tui/bootstrap.rs`）。

## 一条提醒，不是几条

派生上下文把一个 `<system-reminder>` 放在开头，里面依次是 AGENTS.md 的 instructions
小节、skills 小节、agent 类型小节，由 `context::context_messages_full` 组装成一块。
它和用户的 typed message 合并成**一个** user 条目：提醒在前，用户消息在后，中间
一个空行（`context::push_text`）。摘要器（compact）读同一个窗口——前面的 AGENTS.md
指令也在（compact 请求保留它自己的初始上下文）——但不带 skills 列表，因为它跑在
无工具的后端上，不该命名一个它从没被给过的 `skill` 工具（`src/tui/turn.rs`）。

## 与记忆的分工

指令告诉你**怎么工作**，主要由人写；`.zeroth/memory.md` 记**学到了什么**，主要由
代理写。两者老化方式不同（`docs/architecture/memory.md`）。`/init` 这条回路闭环
就是：磁盘上的 AGENTS.md → `Contents of {path}` 小节 → 那一个 `<system-reminder>`
→ 真实 wire → 模型把一个哨兵事实读回来（`tests/live_reminder.rs` 的
`live_the_instructions_section_reaches_the_model`，需要网络与 key）。

## 测试对应

- `crates/zeroth-ui/src/ui/tests/context_view.rs` 的
  `the_user_instructions_come_first`（指令在第一个 user 条目的唯一提醒块里）；
- `tests/live_reminder.rs`（真实 wire 上的三个小节）；
- `tests/api_surface.rs`（公开的 `project_doc` 常量）。

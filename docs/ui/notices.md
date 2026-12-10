# 系统通知：进历史、也进 scrollback

`crates/zeroth-app/src/app/mod.rs` 引用这一页（`docs/ui/notices.md`）：
`record_system_message` 把一条斜杠命令通知记成 `Role::System` 消息，这样它在 resize
时像其它行一样重画；事件循环**同时**把它写进 scrollback。

## 两条路径，为什么都要

- **记进 `App.history`（Role::System）**：使它在 rebuild/resize 之后仍在——历史是屏幕
  的唯一事实来源（`docs/architecture/core-host-split.md`）。
- **写进 scrollback**：提交发生在回合中的检查点 flush 之前；先把在飞的流式段落收进
  scrollback，通知因此排在它所打断的文本**之后**——和工具调用同一个排序技巧
  （不变量 4，`src/tui/commit.rs`）。

## 与 toast 的区别

**toast** 是"该看见但不该留下"的确认与软拒绝：框体上方一行、4 秒后自清、**从不进
历史**（`docs/ui/toast.md`）。notice 则要留下，所以走历史 + scrollback 而不是 toast。
命令自身的信息性提示（如没有可复制内容时 `/copy` 的回答）用 toast，见 `docs/ui/copy.md`。

## 测试对应

`src/tui/commit.rs` 的 notice 排序测试；`scripts/smoke/` 中斜杠命令通知的相位。

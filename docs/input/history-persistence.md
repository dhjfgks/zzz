# 跨会话的输入历史：`history.jsonl`

`src/tui/history_store.rs` 把输入框历史保存在一个 `history.jsonl` 文件里，让 ↑/↓
和 Ctrl+R 能翻到**之前会话**提交过的提示词。纯核心（`App::input_history`）不知道
文件存在：store 在首帧前 `load` 填满它，每轮循环后 `append` 新条目。

## 三道护栏

文件比任何单个会话活得久，所以有三条上限防止它无限增长（模块文档里列全）：条数、
总字节、以及过期清理。旧条目的时间戳 `ts` 来自 `host::unix_secs`（墙钟通过注入进入
纯核心，`src/tui/host.rs`）。

## 读写时机

- **启动**：JSONL 在首帧之前读入（`src/tui/bootstrap.rs`），所以 ↑ 和 Ctrl+R 一开始
  就够得到历史会话的输入。
- **每轮之后**：`take_unpersisted_inputs` 取出本轮记下的输入，`append` 写盘。没有
  记录任何输入的循环这一 drains 是空的，所以流式 tick 不产生 I/O
  （`src/tui/bootstrap.rs` 的循环底部）。

## 与会话历史的区别

这是**输入框**的历史（用户提交过的文本），不是 rollout（对话记录，见
`docs/state/resume.md`）。`/clear` 清掉对话不清这份历史；`/resume` 换会话也不改它。

## 测试对应

- `src/tui/history_store.rs` 的 load/append/裁剪测试；
- `scripts/smoke/phases/037-persist.sh`。

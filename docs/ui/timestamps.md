# 时间戳：谁显示，谁只记录

`crates/zeroth-ui/src/ui/transcript.rs`、theme、`crates/zeroth-kernel/src/session.rs`、
`crates/zeroth-model/src/status.rs` 与 `src/tui/host.rs` 引用这一页（`docs/ui/timestamps.md`）。

## 时间怎么进纯核心

`App` 与 `ui` 是纯的：它们把时间戳、日期、OS 字符串当**值**（`App::set_clock` 模式），
所以每一次读真实世界都汇聚到 `src/tui/host.rs`（`docs/architecture/environment.md`）。
`bootstrap` 注入 `host::local_timestamp`，条目因此带本地时间。

## 三个时钟出口

| 函数 | 用途 |
| --- | --- |
| `local_timestamp` | Ctrl+O transcript 上的戳（`hh:mm AM/PM`） |
| `utc_stamp` | rollout 的写盘戳（`docs/state/resume.md`） |
| `unix_secs` | 输入历史的 `ts`（`docs/input/history-persistence.md`） |

## 谁显示

Ctrl+O transcript 里**只有用户消息**显示墙钟戳：暗色、右对齐、在正文下面独占一行
（`user_stamp_lines`）——那是任何地方唯一显示的戳。AI 回复、工具、回合摘要都**记录但从不
显示**它；内联视图一个都不显示（`crates/zeroth-ui/src/ui/transcript.rs`）。

rollout 的 `MessageRecord.timestamp` 携带这个显示用字符串（可能为空），**原样 round-trip**
——重建视图时不重算、不格式化。

## 测试对应

`crates/zeroth-ui/src/ui/tests/mod.rs`、`src/tui/host.rs` 的格式测试、
`crates/zeroth-kernel/src/session.rs` 的 round-trip 测试。

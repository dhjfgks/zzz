# 输入框的 ↑/↓ 召回

`App::input_history` 支撑 ↑/↓ 在**已提交的提示词**里往回翻，Ctrl+R 反向搜索建在
同一份数据上（`docs/input/history-search.md`）。实现在
`crates/zeroth-app/src/app/input_history.rs`。

## 单会话的额度

`InputHistory` 在内存里有两条上限：`INPUT_HISTORY_MAX_BYTES`（4 MiB）和条数上限。
它们只管这一个会话内记住的条目；跨会话的那份是持久化的 JSONL，见
`docs/input/history-persistence.md`。

## 一般规则：逐字召回

一次提交的提示词按**原样**召回——用户打了什么就回到什么。有两个刻意的例外：
预置的 `/init`、`/bug` prompt 用户从没逐字输入过（rollout 记的是那几 KB 模板），
按字面召回会把它们灌回输入区。所以 `recall_label` 把它们映射回命令串
`/init`、`/bug <problem>`（后者的问题取自 `App.last_bug_report`）
（`docs/state/init.md`、`docs/state/bug.md`）。中断撤销与 hook 拦截路径都走这个函数。

## 记入与清空

- 一次提交记入历史；
- 队列消息（`Tab`）的文本也记入——所以积压的队列虽不随 `/resume` 回来，那些文本
  却跨会话保留（`docs/input/queue.md`）；
- **Ctrl+C 清空草稿并记入历史**，它不是中断（`docs/input/interrupt.md`）；
- 越过最新一条再按 ↓ 会清空输入框（测试 `010-recall.sh` 数 `❯ ` 前缀的次数来验证）。

## 测试对应

- `crates/zeroth-app/src/app/tests/input_history.rs`；
- `scripts/smoke/phases/010-recall.sh`。

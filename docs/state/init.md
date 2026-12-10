# `/init`：生成 AGENTS.md 贡献指南

`/init` 把 `prompts/init.md` 当作一条**普通用户回合**提交（`Action::Submit`），
让模型的工具回路自己去探索项目并写文件。prompt 本身就是这个功能的全部实现——
它要求生成一份 `AGENTS.md` 贡献指南，且**绝不覆盖已存在的**那一份。
`INIT_PROMPT` 常量定义在 `crates/zeroth-model/src/types.rs`，命令注册在
`crates/zeroth-app/src/app/commands/registry.rs`，效果在 `src/tui/commands`。

## 为什么按普通回合提交

不做特殊的工具编排：提交后走的就是任何用户提示词都会走的那条流，于是模型能
读代码、写文件、按需复查。提交前会裁掉尾部空白（`trim_end`），这样召回时能
精确对上命令形式。

## 忙时禁用

任务进行中按 `/init` 会被挡住，弹一条 toast（`/init is disabled while a task is
in progress`）——提交会和正在跑的流抢第二个回合。同样的规则适用于 `/bug`。

## 召回不还原整个 prompt

用户实际只打了 `/init`，但 rollout 记的是那条预置 prompt（约 1.8 KB）。如果
按字面召回，会把用户从没逐字输入过的几千字节灌回输入区；之后一次 Ctrl+C 又会把
prompt 放进 ↑ 历史，破坏"不召回"的约定。所以 `App::recall_label` 把这条预置
prompt 映射回命令串 `/init`（`docs/input/input-history.md` 的通用召回规则在
这里开了个特例）。中断撤销与 hook 拦截路径都走这个函数；命令面板用它把
palette 重新停在这条命令上，即提交前的精确状态。用户手打同样文本时也会走到
这里、重提交同一 prompt，所以什么都不丢。

`/bug` 有同样的待遇：预置的 bug 报告 prompt 召回成 `/bug <problem>`，问题从
保存的报告里取（`docs/state/bug.md`）。

## 生成之后

写出的 AGENTS.md 就是 `docs/state/project-doc.md` 描述的项目文档：下一轮起被
发现、进入 `<system-reminder>`、参与 token 估算。`/init` 本身不改写任何状态。

## 测试对应

- `crates/zeroth-app/src/app/tests/commands.rs`（斜杠命令面板与生成回合）；
- `crates/zeroth-app/src/app/tests/input_history.rs`（召回映射）；
- `scripts/smoke/phases/052-init.sh`。

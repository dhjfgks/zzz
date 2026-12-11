# `/bug`：提交一份脱敏的 issue 报告

`/bug <problem>` 把 `prompts/bug.md` 当作一条**普通用户回合**提交，把 `{REPORT}`
占位符换用户键入的问题，并像 `/init` 一样裁掉尾部空白。之后由模型的工具回路
复现问题、脱敏、用 `cnb issues create-issue` 在 `yxxbc/ZZZ` 建 issue。命令注册与
`BUG_PROMPT` / `BUG_REPORT_PLACEHOLDER` 在
`crates/zeroth-app/src/app/commands/registry.rs`。

## 两条 toast

- 裸 `/bug` 不带问题描述：提示用法
  `Usage: /bug <problem> — files a redacted issue in yxxbc/ZZZ`。
- 任务进行中按 `/bug`：和 `/init` 一样挡住，避免第二个回合和正在跑的流竞争。

## 召回

和 `/init` 同理：rollout 记的是展开后的报告 prompt，但用户只打了命令。
`App::recall_label` 把它映射回 `/bug <problem>`，问题取自 `App.last_bug_report`
——即上一次用 `/bug` 提交的问题。这样被 hook 拦截或中断撤销后，输入区回到
用户见过的命令形式，而不是几千字节的 prompt（`docs/state/init.md`）。

## 测试对应

- `crates/zeroth-app/src/app/tests/commands.rs` 的
  `slash_bug_files_a_report_as_a_prompt_turn_with_the_problem_interpolated`；
- `crates/zeroth-app/src/app/input_history.rs` 的 `recall_label`。

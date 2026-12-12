# 命令行：参数解析先于终端启动

`src/cli.rs` 是 CLI 里**不需要终端就能测**的那一半：会话选择参数、用法文本、退出
提示的形状（`src/lib.rs` 的模块表）。打印与解析后的落地在 `src/main.rs`。

## 会话参数

- `--continue` / `-c`：当前目录下最近更新的会话；
- `--resume <id>` / `-r <id>`：指定 id 的会话；
- 裸 `--resume`：交互式 `/resume` 选择器。

一个带引号的 `[PROMPT]` 会成为所打开会话的**第一轮**。`--continue` / `--resume`
在 tokio runtime 与终端启动**之前**就变成 rollout 路径，prompt 也作为第一轮附上
（`src/main.rs`）。这样 `--help` / `--version` 以及任何解析失败都在普通 cooked 模式
的 stdio 上打印并退出：没有 TUI 闪一下，也没有 raw mode 需要回滚。

其他常用参数：`--max-turns`（整轮里主代理回复的上限，`None` 无上限）、`--max-seconds`（每项任务的执行秒数上限）、`--verbose`
（每步写 stderr；安静的 stderr 只写失败与需要注意的事）、`-p` 无屏运行
（`docs/cli/headless.md`）、`-p --jobs`（`docs/cli/batch.md`）。

## 睡觉模式

`zeroth --sleep "任务"` 等价于 `zeroth -p --sleep "任务"`。默认给每项设置回复轮数和执行时限，并输出 JSON 报告。详见[睡觉模式](sleep.md)、[无屏模式](headless.md)和[批处理](batch.md)。

## 退出提示

会话只要记下过对话，退出时打印一条可复用的命令（`resume_hint`，
`src/cli.rs`）。它在终端恢复**之后**打印，所以两行都落在盒子下方的正常终端流里；
只有 `run` 返回活跃 rollout id（即记过对话）时才显示（`src/main.rs`）。

`main` 无条件恢复终端（关 raw mode、光标落在盒子下方），即使循环因 I/O 错误失败，
然后才报告第一个错误。

## 测试对应

- `tests/cli_help.rs`：执行**真实二进制**（cargo 的 `CARGO_BIN_EXE_zeroth`）检查
  `--help` 页、`[PROMPT]` 语法的失败与版本行。全部离线、确定：每次调用在终端启动前
  打印退出，cargo 挂上的管道正是颜色规则要输出纯文本的非终端流；
- `scripts/live_smoke.sh` 的 L4（`[PROMPT]` 起真实一轮，`--resume {id} "…"` 接着跑）；
- `scripts/smoke/phases/061-cliresume.sh`、`108-cliprompt.sh`、`165-change-directory.sh`。

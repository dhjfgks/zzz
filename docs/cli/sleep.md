# 睡觉模式（Sleep Mode）

把一项有明确验收条件的工作交给 Zeroth，回来时看报告。它是**有截止时间的无屏执行**，不是系统睡眠、定时器或后台守护进程。请保持机器唤醒、网络可用、终端进程存活。先在交互模式用 `/login` 和 `/model` 配好模型。

## 睡前：给任务、边界和验收条件

```sh
zeroth --sleep "修复分页重复问题，补回归测试并复跑。不要提交或推送。请独立验收，列出失败项和证据。" > morning.json
```

`--sleep` 已包含 `-p`，旧写法 `zeroth -p --sleep` 也可以。默认输出 JSON，限制每项 100 次主模型回复及 3600 秒执行时间。按需覆盖：

```sh
zeroth --sleep --max-turns 30 --max-seconds 900 "检查构建失败的原因，列出复现步骤" > diagnosis.json
```

- **权限**：沿用当前项目的规则；不会替你同意审批。需要人工批准时拒绝该操作，关闭权限检查或使用 `master` 时拒绝启动。自动模式仍可执行已获允许的操作。提示词里的“不要推送”不是权限隔离；重要任务请用独立工作副本和最小权限凭据。
- **范围**：时间按执行循环计，不包含所有启动、清理或整批耗时。主模型轮数也不是所有代理的费用上限。跨提供商切换需[显式指定备用模型](headless.md#显式备用模型)。
- **记忆**：读取当前工作目录的项目记忆与用户偏好。不要把临时授权、密钥或某次任务的状态写成长期事实。要关闭内置记忆读写，可在本次命令前加 `ZEROTH_MEMORY_MAX_BYTES=0`。见[记忆与作用域](../state/agent-memory.md)。
- **隐私**：报告可能含模型回复、路径和被拒绝的工具参数。把报告放在受保护的位置，避免提交到仓库。

## 醒来：先确认有没有通过验收

查看命令退出码，并检查 `result`、`sleep_report` 和 `permission_denials`。安装了 `jq` 时可以这样筛选：

```sh
jq '{subtype,session_id,result,error,sleep_report}' morning.json
jq -e '.subtype == "success" and .sleep_report.review == "pass" and .sleep_report.needs_attention == false' morning.json
```

| 看到什么 | 如何处理 |
| --- | --- |
| 退出码 0，但 `review: not_run` | 主模型已结束，没有独立复核；简单问答也可能如此 |
| `fail` / `blocked` / `inconclusive` | 阅读缺陷或证据缺口，再决定是否继续 |
| `stale` | 通过后又有可能影响成果的操作，需要复验 |
| `pass` 且 `needs_attention: false` | 有前台验收意见，仍请核对实际测试、产物和改动 |
| 报告缺失、为空或退出码非零 | 先看 stderr 和退出码；不要把未完成当成功 |

[验收代理](../agents/subagents.md)使用独立上下文，只能读取和搜索文件。调用由模型根据提示决定，不是强制流水线；`pass` 是模型意见，不是测试系统签章。生成 SVG 时，支持视觉的模型可接收[静态预览](../tools/tools.md)，没有看到像素不能声称视觉通过。

## 多个任务与中断恢复

```sh
printf '%s\n' '{"id":"tests","prompt":"复跑单元测试，报告失败用例"}' '{"id":"docs","prompt":"核对命令行文档与帮助页"}' > jobs.jsonl
zeroth --sleep --jobs jobs.jsonl --concurrency 1 > morning.jsonl
```

[批处理](batch.md)默认并发 4，**共享工作目录**，输出按完成顺序每项一行，用 `id` 匹配。多个写入任务可能冲突时用并发 1。记忆写入锁不保护源码。

命令超时退出码为 `124`。进程意外退出后，在原工作目录运行 `zeroth` 查看可恢复会话，或 `zeroth -r <id>` 打开指定历史。先确认外部操作是否已完成，再发下一条指令。[中断恢复](../state/resume.md)不自动重放旧命令。

完整字段、输出格式与退出状态见[无屏模式参考](headless.md)。

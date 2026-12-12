# Headless：`zeroth -p`

`-p` / `--print` 让同一个会话**没有屏幕**地跑一次：同一个 bootstrap、同样的回合
启动、同样的流折叠、通知结算与后续回合，只是 viewport 不画任何东西、也没有按键
读取器。被替换的只是事件循环的终端那一半——`src/tui/headless.rs` 在回复、后台、
子代理通道与进程信号上 select，把会话**定案**的东西交给
`src/headless.rs` 的 `Reporter`，由它决定写出的每一行。

## Sleep Mode：有界无人值守

```sh
zeroth --sleep "修复失败的测试，复跑并报告证据" > result.json
```

`--sleep` 隐含 `-p`，也兼容 `-p --sleep`。使用示例和检查步骤见[睡觉模式](sleep.md)。

默认每项最多 100 次主模型回复、执行循环 3600 秒、JSON 结果。可以显式传
`--max-turns`、`--max-seconds`、`--output-format` 覆盖；批处理仍按每项一行输出。
这不是整批或进程启动的总时限，也不会阻止系统休眠。权限关闭或实际模式为
`master` 时拒绝启动；需要人工批准的操作仍会被拒绝。不会自动重放中断的任务。
检查退出码和结果中的拒绝记录，正常退出不代表验收通过。

### 读懂完成报告

`--sleep` 给主模型的提示要求：实质性改动自行检查后，在允许且工具可用时调用一次
前台 `acceptance` 复核，修复后最多再请它复核一次。这是提示词要求，并非硬性调度；
模型可能未调用。简单问答无需委派。最终答复仍在 `result`。

成功启动的任务在 JSON、流式末条结果及批处理每项中增加 `sleep_report`；
纯文本模式把简报写到 stderr，不改变 stdout 的答案。普通 `-p` 不加字段。

- `outcome` 是运行结果，`review` 是最近一次独立验收的模型意见。二者不要混用。
- `not_run` 未调用；`inconclusive` 非单独前台复核、代理未正常结束、格式错误或只有 PASS 而无正文；
  `pass`、`fail`、`blocked` 对应复核意见。通过后主会话再调用写入、编辑、执行命令或启动代理，
  标为 `stale`，直到再次复核。这不是文件系统监视器，外部改动不在统计内。
- `tool_calls`、`failed_tools`、`file_operations` 统计主会话工具记录、失败次数和成功写入或编辑次数
  （不是去重文件数）。`agent_launches` 为代理启动数。
- `permission_denials`、`stopped_shells`、`stopped_agents` 分别统计拒绝和收尾时终止的后台工作。
  无有效通过意见、运行未正常结束、工具失败、权限拒绝或存在终止项时，`needs_attention` 为真。
  启动前失败时没有这份报告，先看退出码与错误。

## 输入：提示词

三处可以给：

- 位置参数 `zeroth -p "…"`；
- stdin（管道或重定向）；
- 两者都给：参数在前，stdin 作为附注（`<stdin>…</stdin>` 包裹）拼在后面。

规则按 stdin 的**类型**（终端的描述符元数据区分：终端 / 普通文件 / 管道 / 其它可能
永不结束的流）：

| stdin 是 | 行为 |
| --- | --- |
| 终端 | 不读——提示词只来自参数 |
| 普通文件 | 读到结尾 |
| 管道 | 读到写端关闭 |
| 其它流 | 只有**在旁边已有提示词**时、且在 `STDIN_WAIT` 内可读，才读一小段；否则警告“stdin 一直没说话”并继续 |

所以一个从不关闭管道的父进程拖不住运行。两者都空 → 用法错误（人类可读的一句话，
stderr，退出码 2）。非法 UTF-8 换成替换字符并报告。

**没有可用模型时直接报错，不退回离线演示**：CI 任务拿着罐头回复“成功”是配置错误能
造成的最坏结果。

## 输出：三种格式

`--output-format text|json|stream-json`（缺省 `text`）：

- **text**：stdout 只有答案本身；stderr 只在出问题或需要留意时说话。
- **json**：一次运行结束时把结果对象写到 stdout（`subtype`、`is_error`、`result`、
  `error`、`session_id`、`model`、用量与耗时），脚本用 `jq .result` 取。
- **stream-json**：逐条 JSONL 事件——`session.started`、`item.started`（工具调用
  开始）、`item.completed`（定案的历史条目）、`result`。

`--verbose` 把每一步写到 stderr（工具标题、重试、断网、警告）；不开时 stderr 安静。
应用自己的警告一律前缀 `zeroth: `，与结果输出分开。

## 什么时候结束、退出码

运行在**自己**判断结束：没有回合在飞、队列为空、没有子代理还在跑——然后停掉仍在跑
的后台命令，按这次运行挣到的状态退出：

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功 |
| 1 | 失败（模型报错、回合失败、答案被截断等） |
| 2 | 用法错误（没有提示词、参数不合法） |
| 124 | 超出 `--max-seconds`，结果类型为 `error_max_seconds` |
| 130 / 143 | SIGINT / SIGTERM |

**信号是处理过的，不是挨打的**：shell 活在自己的会话里，按 SIGINT 默认动作死掉会
留下孤儿进程。收到信号时按 TUI 的方式关闭（停后台、结束子代理、写一条中断的
结果），然后退出。

## 显式备用模型

默认不跨提供商切换。仅本次调用可指定一个已配置的备用提供商和模型，例如：

```sh
zeroth -p --fallback-model ollama:qwen3:8b --max-seconds 600 --output-format json "分析测试失败原因"
```

**使用该参数即允许把主请求的完整上下文（包括历史消息、文件内容和附件）发给备用端。**
按第一个冒号分隔，模型名中允许包含冒号。备用端使用自己的地址、协议与密钥，不沿用
主端凭证或通用密钥。未知、禁用或缺少必需凭证的备用配置会在提交任务前报错。

只在主代理首次请求的首次尝试尚未输出文字、推理或工具增量，且出现可重试的网络错误、
408、429、500、502、503 或 504 时直接切换一次。鉴权失败、用户取消和中途断流不会触发换端。
备用端沿用常规重试，失败时不会切回。该次换端仍计为一次模型回复，权限与时间预算不变。
切换后本次任务后续主代理请求继续走备用端，不修改保存的默认模型。子代理、摘要、标题和
权限分类等独立请求不切换。结束时标准错误提示换端，单任务结果的 `model` 显示实际备用目标。
批处理每项独立判定，指定 `--out-dir` 可查看每项日志。

## 任务时间预算

`zeroth -p --max-seconds 600 --max-turns 20 "运行测试并报告失败原因"` 同时限制时间和主代理回复数。
默认不设时限；秒数为正整数。每项任务在进入执行循环时单独起算，不含排队、读取输入或
启动初始化。等待模型、重试、工具执行和等待子代理都消耗时间，输出不会重置计时。
到期后通过事件循环取消任务并清理后台进程，不是强杀进程；同步操作与退出清理可能让总耗时
超过指定秒数。批处理单项超时不清空其他任务，该项报告的 `exit_code` 为 124。

## 与 TUI 共用的一切

- 权限模式（`--permission-mode`，只对本运行生效、**不持久化**）、钩子、机密、
  技能、子代理、`--max-turns` 预算、自动压缩，全部走同一条路径。
- `--max-turns` 只数 **lead 的模型回复**：子代理与压缩的请求不花它。
- 会话照常写 rollout，`-p` 之后 `-c`/`-r` 可以接上。
- `--jobs` / `--concurrency` / `--out-dir` 让一个进程跑一批独立会话
  （`docs/cli/batch.md`）。

## 测试对应

- 提示词输入：`src/headless.rs` 的单元测试
  （`a_terminal_is_untouched_unless_dash_asks`、`a_file_is_always_read_to_its_end`、
  `a_pipe_is_read_until_the_writer_finishes`、
  `a_stream_beside_a_prompt_is_read_only_while_it_stays_active`、
  `bad_bytes_become_replacement_chars_and_are_reported`、
  `the_argument_alone_seeds_the_prompt`、`piped_text_beside_an_argument_is_tagged`、
  `piped_text_without_an_argument_is_the_prompt`）。
- 格式标签：`all_formats_round_trip_through_their_labels`、
  `format_labels_are_read_exactly`。
- 报告形状与退出码：同文件的 `Reporter` 测试；端到端 `tests/headless.rs`。
- CLI 语法与帮助页：`tests/cli_help.rs`。

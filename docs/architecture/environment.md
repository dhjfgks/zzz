# 环境上下文：让代理知道自己跑在哪

系统 prompt 在 "Zeroth" persona（`prompts/zeroth.md`）之外，还会折进**运行环境**——
日期、OS、用户、cwd——让代理有上下文感知（`src/tui/config.rs` 的 `system_prompt`）。
`ZEROTH_SYSTEM_PROMPT` 可替换 persona；空覆盖意味着完全没有系统 prompt
（`with_system_prompt` 丢掉空白）。环境那段无论哪种情况都折进去。它在启动时解析
一次，此后循环重建的每个后端（`/model` 切换、Ctrl+T 思考变更、能力探测）都克隆继承它。

## 默认提示词的完成条件

以用户要求的结果为准。写入、解析和构建成功各自只说明对应步骤通过；一项检查覆盖
全部要求就结束，存在具体缺陷才修复并复验。视觉产物在条件允许时渲染并查看，不能看图时
说明限制。无屏运行在最终输出前收集验证结果。这是模型指引，不是运行时强制门禁。
单句视觉任务的对照方法见 [鹈鹕实验](pelican.md)。

## 四样事实的采集

都在边界层 `src/tui/host.rs`，纯逻辑在 `zeroth::llm::backend`：

- **本地日期**：`local_date()`，形如 `Sunday 2026-07-19`（周几 + ISO 日期）；
- **OS**：`os_context()`，平台名（`std::env::consts::OS`），Linux 上从
  `/etc/os-release` 补发行版——`linux (Ubuntu 24.04.4 LTS)`；文件缺失或非 Linux 时
  退回裸平台名。解析是纯函数 `os_release_name`；
- **用户**：`user_context()`，进程运行的账户，例如 `root` 或 `devuser`——让代理知道
  自己是不是 root。**effective uid** 决定名字（`whoami` 的语义）；名字取自
  `/etc/passwd`，否则 `$USER`/`$LOGNAME`/`$USERNAME`（macOS 与目录服务账户不在文件里）。
- **cwd**：会话的工作目录。

## 为什么 euid 重要

探针里的命令是真跑的，所以"用户是谁"必须是**真实用户**：模型会不会想到用 `sudo`
全看这一点（`examples/session_probe.rs`）。`process_uid` 同时是后台任务的根
（`docs/tools/background.md`）和环境里的 `User` 行。

## 其他时钟/身份出口

`host.rs` 还回答墙钟问题：`local_timestamp`（Ctrl+O transcript 戳）、`utc_stamp`
（rollout 写盘戳）、`unix_secs`（输入历史 ts）——见 `docs/ui/timestamps.md`、
`docs/state/resume.md`、`docs/input/history-persistence.md`。

## 测试对应

- `crates/zeroth-host/src/update.rs`、`examples/session_probe.rs`；
- `scripts/smoke/phases/127-environment.sh`。

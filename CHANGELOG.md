# Changelog

All notable changes to Zeroth are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[semantic versioning](https://semver.org/spec/v2.0.0.html): a version is
`X.Y.Z` (latest), `X.Y.Z-rc.N` (rc) or `X.Y.Z-dev.DATE.N` (dev).

## [Unreleased]

## [0.0.0-dev.20261214.3] - 2026-12-14

### Added

- MCP 客户端（`crates/zeroth-mcp/`，`docs/tools/mcp.md`）：连接外部 MCP
  服务器（stdio 子进程与 Streamable HTTP），工具以 `mcp__<server>__<tool>`
  注入模型工具目录；只读自报的工具免询问，其余走权限门并可按服务器
  记住；项目 `.mcp.json` 经启动审查（指纹信任）后才拉起；`/mcp` 查看状态。

### Changed

- README 改为中/英/日三语，顶部施工横幅，安装走 GitHub raw 脚本；
  移除赞助与官网链接，新增 `NOTICE`（含 yxxbc/Zeroth 链接）。

## [0.0.0-dev.20261214.1] - 2026-12-14

### Added

- 新增 Command Code provider（Provider API）：GOAT/Pro/Max/Team 的 key
  直接走 `https://api.commandcode.ai/provider/v1`，Claude 系列按模型
  切换到 Anthropic `/messages`，其余走 chat；Go 套餐不在本行列
  （`docs/providers/commandcode.md`）。
- Command Code 接入补齐：chat 使用顶层 `reasoning_effort`，off 档按它的
  拼写发 `off` 而不是 `none`；DeepSeek V4.1 Flash 与 Muse Ember 1.1 带静态
  档位，Muse 标记 `reasoning_off = false`（它对两种关闭拼写都返回 400，Ctrl+T
  不再提供 Off）。按 host 识别 `upgrade_required`、`MODEL_NOT_IN_PLAN`、
  402、429、413 与 ZDR 拒绝，并给出可执行的下一步。

### Fixed

- Chat 工具轮重新回放 `reasoning_details`：生产的 `drain_stream` 之前把
  `capture_details` 固定为 `false`，Muse 的加密推理和 OpenRouter 的不透明块
  在下一轮被丢掉，模型可能只剩旁白、没有正文。现在统一捕获，并按
  `ChatReasoningRoute` 只回放到同一路由（`crates/zeroth-providers/src/openai.rs`）。
- DeepSeek 请求跨人类轮次不再掉缓存：`WireHistory::restore` 此前把所有
  路由的推理状态都剥掉，下一轮发出的 `reasoning_content` 变空串，
  渲染前缀从第一条工具助手起对不齐上一请求输出端的缓存单元。现在
  Chat 路由的文本回放跨轮保留（官方要求带工具请求全量回传历轮推理
  拼接），其余路由仍剥离。

### Changed

- 主仓库与发布流水线迁至 GitHub：CI、Release 与站点部署均由
  `.github/workflows/` 承担，更新检查与安装脚本改走 GitHub 的
  release 页面与 raw 路径，仓库链接（README、`Cargo.toml`
  `repository`、捐赠与反馈入口）一并切换。此前的平台专属机器人
  集成不再保留。

## [0.0.0-dev.20261212.1] - 2026-12-12

### Fixed

- 修复后台日志和完成通知裁到中文或表情符号中间时的崩溃，保留超长末行的尾部。

### Changed

- 模型响应的网络接收队列限制为 16 块，错误正文只保留前 64 KiB。
- 限制命令原始输出队列容量，持续输出时仍按批检查中断、超时和后台交接。
- 只读工具的重复提醒同时比对参数和文本结果，不再把不同段落或内容变化后的复验当成原地打转。
- 后台输出和无屏模型文本按批消费，保留事件顺序，在控制事件后交还调度权。
- 默认系统提示词按交付结果验收，视觉任务优先检查渲染效果；无屏运行在结束前收集验证结果。
- 并行批处理在标准错误提示共享工作目录，默认并发仍为 4。限制结果队列容量，按需流式写入日志。
- 终端复用回复批次缓冲区，绘制与命中测试不再分别复制可见窗口。

### Added

- 无屏任务可显式指定 `--fallback-model provider:model`，首请求尚未输出时允许跨提供商切换。
- 无屏运行新增 `--max-seconds`，支持每个批处理任务独立限时。超时取消并清理，返回退出码 124。
- 重启时列出当前目录的中断会话和最后阶段，由用户选择是否接续。载入中断会话不回滚文件、不重放命令。
- 仓库工作流迁至 GitHub：CI、Release 与站点部署由 `.github/workflows/`
  承担，Issue/PR 模板随之迁入 `.github/`。
- macOS 发布产物由 Release 工作流的 macOS runner 与 Linux 产物在同一次
  发布中创建并上传（不再分两段追加）；细节见
  `docs/integrations/macos-release.md` 与 `docs/ops/release.md`。

## [0.0.0-dev.20261211.7] - 2026-12-11

### Fixed

- 发布上传现在给 GitHub API 请求带 `Accept: application/json`，并在创建 Release 时提交 `target_commitish`（tag 指向的提交），修复发布阶段的 406/400 失败。

## [0.0.0-dev.20261211.6] - 2026-12-11

### Fixed

- GitHub 发布流水线只构建 Linux（amd64/arm64）产物：macOS 目标只能在 macOS 宿主机编译，放在只有 Linux 节点的 GitHub SaaS 上会硬性失败；需要 macOS 产物时接入自托管 mac 节点。

## [0.0.0-dev.20261211.5] - 2026-12-11

### Fixed

- 发布闸门在未注入令牌变量时正确初始化令牌并回退到 `GH_TOKEN`，避免 `set -u` 下的未绑定变量错误。

## [0.0.0-dev.20261211.4] - 2026-12-11

### Fixed

- 发布闸门在 GitHub tag_push 未注入 `--token-var` 指向的变量时回退到 `GH_TOKEN`，避免令牌检查误报为空。

## [0.0.0-dev.20261211.3] - 2026-12-11

### Fixed

- 修复 GitHub 迁移遗留的发布闸门缺陷：闸门现在接受以令牌值传入的 `--token-var`，并以该 commit 在 main 上的 push 构建作为 CI 证据（`--github`），使 tag_push 发布流水线不再在第一阶段失败。

## [0.0.0-dev.20261211.2] - 2026-12-11

### Fixed

- DeepSeek 的缓存命中不再被空嵌套读数吞掉：一些兼容网关在
  `prompt_tokens_details.cached_tokens` 里附一个 0，同时又正确上报顶层的
  `prompt_cache_hit_tokens`；现在正的嵌套读数优先，为 0 时回退到顶层，命中缓存
  的回合不再被误算成全新输入。
- `write` 预览不再落后于快速模型：带流式工具参数的事件批次改走立即帧（120 fps
  帧下限）而不是纯文本的 32 ms 合并节拍；每个参数片段的 token 估算不再为计数
  临时拼一个字符串。端到端吞吐测试 `experiments/throughput/lab.py` 以最快速度流
  5000 行写入，回合在约 0.04–0.13 s 完成且落盘文件逐字节一致。
- 并行工具批次的 worker 上限不再固定在 8：现在按机器物理核数（上限 64）取，
  16/32 核机器上独立的 `read`/`grep`/`glob`/不同文件的 `write` 能用满机器；批次
  仍不会开启多于调用数的线程。

## [0.0.0-dev.20261211.1] - 2026-12-11

### Changed

- 项目工作流与仓库链接整体迁移到 GitHub：`.github/workflows` 由 `.github/workflows/ci.yml` 取代，Issue/PR 模板迁到 `.github/ISSUE_TEMPLATE`，发布、更新检测与安装脚本改用 GitHub 的 Release 接口与 raw 地址。
- Windows/macOS 平台 CI、Cloudflare 站点部署的凭证注入方式按 GitHub 流水线语法重写；发布演练通过分支页的手动按钮触发。

### Fixed

- `show_image` 的图片画在这一轮对话的末尾——最终答复之后、回执之前——而不是挂在
  可被 C11 折叠掉的工具单元格下面：折叠的回合不再让图片整张消失，图片也不会夹在
  工具和答复之间。
- GitHub 链接现在和原 GitHub 链接一样可辨：`github.com` 有独立品牌字形，GitHub 的
  PR / issue 行显示分支与 issue 字形；受限容器缺少 `/proc` 探测能力时跳过依赖
  内核证据的终端测试；`cargo doc` 不再把公开类型链接到私有字段。
- A `web_fetch` cell's URL is now the link itself, with the target taken
  verbatim from the `url` argument: parentheses, commas and periods survive an
  ellipsized display. The fetch layer already passed them through; only the
  cell had no link carrier.
- `glob` and `grep` write every path as a JSON string (`"src/main.rs":12:…`) and
  parse `rg --null` internally, so a filename containing newlines, carriage
  returns or colons can neither split a row nor forge a `file:line:` prefix. The
  TUI unquotes paths for display and links; old unquoted output still parses.
- On macOS, glob matching normalizes the pattern and walked path to NFC before
  comparing, matching APFS's normalization-insensitive `read`/`open`: an NFC
  pattern now finds an NFD on-disk name instead of reporting a different result
  from the two tools.
- A lone file path with spaces or non-ASCII characters now becomes one clickable
  link row instead of a few fragments: the whole line is the target, with spaces
  and UTF-8 bytes percent-encoded in its `file://` URI. A prose line that merely
  starts with a path still links only that token; a relative path still resolves
  against the session cwd, and a missing file still reports `file not found`
  when opened.
- Returning to the terminal tab no longer redraws the screen. Terminals re-report
  the current geometry for reasons unrelated to layout (tab switch, window
  re-show, tmux re-attach), and `resized` treated that as a resize: it threw away
  the diff baseline and repainted everything — about 9 KB of identical output in
  the full-screen mode. A same-size report is now a no-op, and a height-only
  change keeps the committed scrollback instead of reflowing it.
- `ZEROTH_TIMING`'s `request.context-bytes` now reports each chat/tool request's
  exact `Content-Length`, including tool arguments and images, instead of one
  text-only sum taken at the human turn's start. The old number could miss most
  of a long tool loop's upload (`docs/providers/request-size.md`).

### Changed

- A model row can now name its own wire (`wire_api` under
  `[[providers.<id>.models]]`), and OpenCode Go's Muse Ember 1.1 Free row uses
  it: the block stays Chat Completions while Muse goes to `/responses`, which is
  the API the catalog recommends for it. An unknown spelling leaves the
  provider's wire in place.
- The Responses wire now replays the `message` phase (`commentary` /
  `final_answer`) it received and asks for `reasoning.encrypted_content`
  even when a reasoning-capable model has no effort selected. Phases stay with
  their original message items; only post-call commentary loses its phase to
  avoid a gateway rejection. Replay is route-scoped and respects current tool
  arguments, so it cannot undo argument folding. This prevents premature stops
  in multi-step tasks without treating transitional prose as a final answer.
- The interactive UI has one implementation: the full-screen, alternate-screen
  frame. The inline viewport, scrollback commits, `--inline` / `--fullscreen`,
  `ZEROTH_TUI`, `ScreenMode` and the footer's agent-roster selection are gone;
  `--inline` and `--fullscreen` are now rejected as unknown arguments. `Screen`
  composes every frame from `App` history, diffs it against the previous frame,
  and leaves the alternate screen on exit; `-p` remains the headless run over
  the same session. A screen-tall framed menu still shows its bottom-anchored
  tail in full screen, and its clipped top is not separately scrollable.
- The default `Zeroth` theme is now **Focus**, an attention-first palette:
  neutral graphite surfaces, three readable ink tiers, and a single cool accent
  reserved for the live action (spinner, caret, selection, running tool).
  Success/error/warning stay small signals; diff backgrounds are nearly
  invisible; footer model/cwd/branch, settled tool names, thinking, inline code,
  list markers and quotes use the neutral ramp. The code theme follows with
  three syntax hues (keyword cyan, string sage, number sand) instead of
  Dracula's rainbow.
- A fast reply no longer pays loop-bottom bookkeeping once per delta: the TUI
  drains reply events in a bounded batch, skips the loop-bottom work for
  live-only deltas (text, reasoning, streamed tool arguments/output) and asks
  for one frame per batch at 32 ms. In `experiments/throughput` a 5,000-line
  `write` against a burst stub dropped event-loop iterations from about 33k to
  5k and the final answer from about 0.33s to 0.17s.
- The main conversation now has an action guard. After six read-only tool rounds it
  adds a visible `Action check` note; a text-only completion that promised a change
  without an `edit`/`write` gets one `No action yet` continuation. User messages
  delivered mid-turn take precedence: a pending steer is delivered before any
  synthetic note, resets the read-only budget, and the turn keeps going. Subagents
  and compact turns keep the old behavior (`docs/architecture/unfinished-replies.md`,
  `docs/input/queue.md`).
- The agent prompt now says never to end on a promise of future work, to make the
  first edit after about four read-only calls (or ask the one blocking question),
  and not to read the same file twice in a turn.
- Old tool-call arguments and same-turn Chat reasoning are folded in the same age
  tiers as tool outputs. A `write`/`edit` payload or bash heredoc no longer
  re-uploads in full for the life of a session, and a long tool chain stops
  replaying every earlier `reasoning_content` / `reasoning_details`. Anthropic
  thinking blocks and Responses encrypted reasoning items still replay verbatim,
  and folded arguments stay valid JSON.
- The agent prompt now states the shell rule for a path whose name begins with
  `-`: write it as `./-name` or put `--` before the operand list.
- The default status spinner is now `pulse` — one dot breathing from dim to bright.
  It moves without sweeping or hopping, so the earlier default (`gravity`, a ball
  hopping a braille track) is still one `/spinner` away, but a session that has
  never touched `spinner.json` starts on the quieter style.

### Added

- `/queue` opens a pending-message manager above the composer. Every steered or
  queued message is listed in dispatch order and can be cancelled or recalled
  individually — first, middle or last — with `Ctrl+X` clearing the backlog.
  Steered messages now carry a stable id, so a cancel cannot hit the wrong
  duplicate and loses the race safely to the backend's `take`: a message the
  model already read is reported as delivered instead of vanishing.
- Tool details settle as soon as each call ends. While a turn is in flight, a
  finished tool keeps one branch line — `Edit(f) · +1 -1`, `Read(f) · 16 lines`,
  or a command's first output/error line — and only the running call keeps its
  live tail. Click or Ctrl+O expands the body; the turn-end C11 collapse is
  unchanged.
- `/usage` opens a read-only ledger of every request since launch — requests,
  input/output, cache reads/writes and the cache share, as the provider reported
  them. The footer's second row keeps only the context gauge and the background
  shell count; the lifetime tally moved to this page, and `/context` dropped its
  `Since launch` row so the same ledger has one home.
- The built-in `zeroth-project` skill is gone. Self-description lives in the
  prompt, which is the thing already being sent; seeding a copy to every user's
  disk and then telling the model to go read it was one indirection too many.
  `frontend-design` remains the only seeded skill, and its assets are the only
  thing `include_bytes!` reaches for — the old `logo.png` was never committed,
  so a fresh clone could not build.
- `glob` gained `sort: "mtime"` (newest first, applied before `limit` so the
  cutoff cannot drop what just changed) and `directories_only` (directories
  derived from where files actually live, so empty ones stay out).
- `remember` is no longer a deferred tool: a schema fetched by `tool_search`
  first is a tool the model reaches for less, and memory only works if it is
  cheap to use.
- `/search <text>` finds past conversations that mention it: it scans the
  `message` records of every rollout (skipping `tool` output and reasoning
  noise), then opens `/resume` with only the hits and a per-row `[N hits]`
  badge. About 240 ms over 191 sessions / 130 MB.
- Wire formats now register through one `wires::Wire` trait instead of a
  `match WireApi` in every module: adding a wire is one new file, one trait
  implementation and one registry line. The model listing, auth header, base
  grammar and failure advice are wire-owned defaults.
- The input box keeps a text selection: drag inside it to select, `Cmd+A` (or
  `Ctrl+Shift+A` where the terminal does not forward `Cmd`), and typing or
  `Backspace` replaces the selected run in one step.

## [0.0.0-dev] - 2026-12-06

First development build of the rebuilt Zeroth: a terminal agent that keeps the
whole conversation in context, drives real tools, and stays out of the way.

### Added

- Full-screen terminal UI: streaming replies with syntax-highlighted diffs, a
  live task checklist, an inline permission prompt, and a status strip carrying
  the model, the thinking level and the context gauge.
- Tools: `read`, `write`, `edit`, `bash`, `grep`, `glob`, web search and fetch,
  memory, tasks, and `AskUserQuestion`.
- Subagents: a typed roster, background agents, and `agentsend` / `agentswait`
  for following one up after it settles.
- Skills, lifecycle hooks, and `AGENTS.md` project instructions.
- Providers: DeepSeek, OpenRouter, Anthropic, Cline, OpenCode Go and Ollama
  Cloud over their own wire formats, plus local servers (Ollama, LM Studio,
  llama.cpp) and any OpenAI-compatible endpoint from `providers.toml`.
- Prompt caching on the wires that need explicit breakpoints, and reasoning
  replay across tool rounds on all three wire formats.
- Headless mode (`zeroth -p`) with `text`, `json` and `stream-json` output.
- Sessions: `/resume`, per-directory model selection, checkpoints, Esc-Esc
  backtrack, and `/compact` with a context-usage breakdown.
- Update checks with three channels — `latest`, `rc`, `dev` — chosen from the
  installed version's own shape.

### Changed

- The footer is two fixed rows instead of one. The location — cwd and
  `(branch*)` — sits on top; the cumulative tally (`↑ ↓ R W CH%`), the context
  share (`9.7%/272k (auto)`), the shell count and the model chain share the row
  below, with the permission mode still pinned to the right edge. One row
  could not hold "where I am", "what this session cost" and "how full the
  window is" without every part becoming an abbreviation that ate the next
  one's budget; two rows give each its own theme. The six-cell `▰▰▱▱▱▱ 34%`
  bar is gone — six cells cannot show a decimal, and 34% used to land in the
  third cell as 33%, so the bar and the number contradicted each other. The
  height is constant whenever a session exists, so a shell starting or the
  context filling still cannot move the conversation.
- `CH{share}%` only appears once something has been read from the cache; a
  `CH0.0%` on a fresh session measured nothing.

- The codebase is its own project from top to bottom: every crate, prompt,
  script and test carries Zeroth's own expression, measured rather than
  asserted. `THIRD_PARTY.md` lists what is redistributed from elsewhere.

[Unreleased]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261214.3...HEAD
[0.0.0-dev.20261214.3]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261214.1...v0.0.0-dev.20261214.3
[0.0.0-dev.20261214.1]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261212.1...v0.0.0-dev.20261214.1
[0.0.0-dev.20261212.1]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.7...v0.0.0-dev.20261212.1
[0.0.0-dev.20261211.7]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.6...v0.0.0-dev.20261211.7
[0.0.0-dev.20261211.6]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.5...v0.0.0-dev.20261211.6
[0.0.0-dev.20261211.5]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.4...v0.0.0-dev.20261211.5
[0.0.0-dev.20261211.4]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.3...v0.0.0-dev.20261211.4
[0.0.0-dev.20261211.3]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.2...v0.0.0-dev.20261211.3
[0.0.0-dev.20261211.2]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev.20261211.1...v0.0.0-dev.20261211.2
[0.0.0-dev.20261211.1]: https://github.com/dhjfgks/zzz/compare/v0.0.0-dev...v0.0.0-dev.20261211.1
[0.0.0-dev]: https://github.com/dhjfgks/zzz/releases/tag/v0.0.0-dev

# 三方适配：索引与待办

这一页列出 zeroth **主动对别人说话**或**读别人的东西**的地方，以及还没做的部分。
规则只有一条：适配要么**她自己给的接口**，要么是**公开可查的协议**；不猜、不读别人
的私有文件来"兼容"。

## 现有

| 对象 | 方向 | 实现 | 文档 |
| --- | --- | --- | --- |
| **herdr**（agent 复用器） | 上报状态、给恢复命令 | `crates/zeroth-host/src/herdr/` | `docs/architecture/herdr.md` |
| 终端图形协议（kitty / iTerm2 / sixel / half-block） | 画图 | `crates/zeroth-media/src/images/` | `docs/ui/images.md` |
| tmux / screen / zellij | 只做检测（窗格内协议可信度） | `crates/zeroth-media/src/images/store.rs` | `docs/ui/images.md` |
| 各家模型 API（OpenAI 兼容、Anthropic、Responses、Ollama） | 请求/流式 | `crates/zeroth-providers/` | `docs/providers/llm.md` |
| GitHub Issue | 收（收件箱） | `crates/zeroth-inbox/` | `docs/integrations/github-inbox.md` |
| 钩子（`hooks.json`，兼容 Claude Code 的 `$CLAUDE_PROJECT_DIR`） | 被调用 | `crates/zeroth-kernel/src/hooks/` | `docs/tools/hooks.md` |

## 待办

### 1. herdr（先做，见 `docs/architecture/herdr.md` 的「还没做的」）

- `/hooks` 或 `/context` 里显示上报状态（连不上时用户要能知道）。
- 多客户端：每个会话一份窗格标记。
- `seq` 跨重启的持久化，等 herdr 提供水位查询。
- 恢复命令后补（会话写盘前先不带）。

### 2. MCP 客户端（已完成，见 `docs/tools/mcp.md`）

`crates/zeroth-mcp/` 是完整的客户端：stdio 与 Streamable HTTP 两种传输、
`initialize` 握手、`tools/list` 分页、工具以 `mcp__<server>__<tool>` 注入
工具循环，只读工具免问、其余逐次批准（按服务器记住）。项目 `.mcp.json`
按内容指纹信任。仓库内最小服务器 `tests/support/mcp_echo_server.py` 供
`crates/zeroth-mcp/tests/end_to_end.rs` 回归；界面把同批 MCP 调用收拢成一个
单元格。剩下的边界（服务器回调、断线重连、旧式 SSE 传输）列在协议页末尾。

### 3. Claude Code 兼容面（只读公开格式）

现在只有两处：钩子的 `$CLAUDE_PROJECT_DIR`，以及**刻意不读** `.claude/agents`、
`.claude/skills`（别人的产品目录，技能/代理会改变行为，悄悄继承等于让别人改写你的
助手）。要不要再多走一步，需要项目所有者决定：

- `CLAUDE.md` 当 `AGENTS.md` 读？——**倾向不做**：一份文件两套名字，冲突时谁赢
  没有好答案，不如只认自己的。
- `.claude/settings.json` 的钩子直接导入？——**倾向不做**，但可以做"检测到就提示
  用户手动复制"，把决定留给用户。

### 4. 终端复用器的其它约定

- tmux 的 `allow-passthrough`（kitty 图形透传）现在靠用户自己开；可以做一条
  启动提示。
- zellij 的窗格查询：目前仅用于降低图形协议的置信度，没有像 herdr 那样上报。

### 5. 编辑器 / IDE

暂不做。没有公开、稳定的接口时，"适配"只会变成猜测，而猜测的代价由用户承担。

## 判断是否做成

一个适配算"做完"，需要同时满足：

1. 有**纯函数层**的单元测试（判定、拼装），和一条**端到端**验证（真实服务器/真实
   复用器/真实终端，或仓库内的 fixture）。
2. **失败不拖慢主循环**：所有网络/进程交互在后台线程，带超时与退避。
3. 文档写清"谁的接口、哪个版本、变了怎么办"。

# MCP 客户端：外部服务器的工具

**现状：Zeroth 是 MCP（Model Context Protocol）客户端。** 它连接外部
MCP 服务器——本地子进程（stdio）或远程端点（Streamable HTTP）——把它们的
工具以 `mcp__<server>__<tool>` 的名字注入模型的工具目录，并通过同一套
工具循环执行（`crates/zeroth-mcp/`，接线见 §接入）。

## 配置

服务器定义从两个文件读，格式与 Claude Code 的 `.mcp.json` 兼容：

- **用户配置** `~/.zeroth/mcp.json`：直接加载并连接，不需要审查——那是你
  自己写的文件。
- **项目配置** `.mcp.json`（当前工作目录）：只有在你信任过它的内容之后
  才会连接。信任按**内容指纹**记录在 `~/.zeroth/mcp-trust.json`：配置
  一改，指纹就变，旧信任自动失效，下次启动会重新问。未被信任的项目配置
  不会被连接。

每个文件都是一个 `mcpServers` 对象，键是服务器名，值是该服务器的定义：

```jsonc
{
  "mcpServers": {
    "echo": {
      "command": "python3",
      "args": ["tests/support/mcp_echo_server.py"],
      "env": { "ECHO_MODE": "loud" }
    },
    "wiki": {
      "url": "https://mcp.deepwiki.com/mcp",
      "headers": { "Authorization": "Bearer …" }
    },
    "off": { "command": "…", "disabled": true }
  }
}
```

- 有 `command` → stdio 子进程；有 `url` → HTTP。两者都没有的行被跳过并
  留一条警告。
- `disabled: true`（或 `enabled: false`）的服务器只保留定义、不连
  （`/mcp` 里会显示为禁用）。
- `timeout` / `timeout_secs`（秒）可选，缺省 60 秒：握手的那次往返以及
  每次 `tools/call` 的上限。
- 一台服务器坏掉（命令不存在、握手失败、工具列不出来）只跳过它自己，
  并留一条简短说明（启动时弹 toast，完整列表看 `/mcp`）；其余服务器
  照常。

## 传输与协议

握手按 MCP 标准走：每个连接先 `initialize`（报自己的协议版本
`2025-03-26`、clientInfo），服务器回它支持的版本后发一条
`notifications/initialized`，然后才 `tools/list`。版本协商取双方交集；
服务器报了我们不认识的版本就接受它的、继续走（工具调用的形状在各版本
里是稳定的）。分页的 `tools/list` 会跟完 `nextCursor`。

- **stdio**：子进程的 stdin/stdout 上换行分隔的 JSON-RPC 2.0；服务器
  发到 stderr 的东西不会被读，会堵死前我们就直接丢进 `Stdio::null()`。
  服务器在会话结束时被收到 SIGTERM 式收尾（`kill`）。
- **HTTP**：Streamable HTTP——`POST` JSON-RPC 到 `url`，带
  `Accept: application/json, text/event-stream`，服务器回的
  `Mcp-Session-Id` 头会在后续请求里带上。响应体既可是普通 JSON，也可是
  一串 SSE 事件（取 id 匹配的那一条）。

协议层不做任何自动重试：一次调用要么在超时内回来，要么当次以错误
文本回给模型——重试会让副作用类工具重复执行。

## 工具如何进模型

每台服务器的每个工具变成一条函数定义，名字是
`mcp__<server>__<tool>`（`<server>`/`<tool>` 里的非 `[A-Za-z0-9_-]`
字符折成 `_`，整名截到 64 字符——主流供应商工具名的上限）。工具的
`inputSchema` 原样透传给模型；服务器没给 schema 的，补一个空对象
schema。描述前面加一行来源：`[MCP <server>] <description>`。

调用结果（`tools/call` 的 `content`）按 MCP 的约定拍平：文本块拼成
纯文本回给模型，`isError: true` 把这次调用记成失败，图片等非文本块
折成一行占位说明（模型侧一律是文本通道）。

并行批次里，MCP 调用与其它工具一样可以同批跑；界面把同批调用按
`(MCP)` 收拢成一个单元格（见 `docs/ui/tool-groups.md`）。

## 权限

MCP 工具不共享内置工具的免问待遇——它们可能写文件、发请求、改状态。
判定按服务器对工具的自报（`annotations.readOnlyHint`）：

- **自报只读**（`readOnlyHint: true`）：不发问，直接跑。与 `read` 同档。
- **其余**（缺省、或自报会写）：每次调用都要你批准。提示框写清服务器
  和工具名，选项是「允许并记住：不再询问 `<server>`」——记的是**服务器
 _uid 范围**：同一会话里这台服务器的其它工具直接放行，不用每次点。
  记忆只活在本次进程里，不落盘（改配置、重启即失效）。

注意一个诚实边界：`readOnlyHint` 是服务器的**自报**，不是证明。
Zeroth 信任的是"你配置的这台服务器"，不是逐次验证它真的只读——与
`web_fetch` 免问同理（`docs/tools/web-search.md`）。想要硬管控就不要
把不可信服务器写进配置。

## 启动审查

项目 `.mcp.json` 首次出现（或内容变了）时，启动审查会多出一页：
列出每台服务器的名和连接方式（命令与参数，或 URL），你逐项决定。
这里要留意的和 hooks 一样：**第一页的"全部信任"是把这一页所有东西
一起批**，MCP 页排在 hooks 页之后，前面的批准不会顺带批掉它（审查
是一页一页确认的）。

批了就把指纹写进 `~/.zeroth/mcp-trust.json`，并**当场连上**这些
服务器、把工具挂进本次会话的后端（不用重启）。拒了就不连，本次启动
结束——信任记录不会被写。

## `/mcp` 命令

- `/mcp`：一张表——每台服务器连没连上、它有哪些工具（只读的标
  `read-only`）。没配任何服务器时说一声去哪配。
- `/mcp trust`：手动信任当前目录的 `.mcp.json`（等价于在审查页批它），
  之后立刻连接并挂载。配置没变过（指纹已在信任库里）时只报告已信任。

子 agent（`agent` 工具派出的）与主 agent 共享同一份注册表：规格和
执行都接得上。

## 自测

仓库里有一个最小 stdio 服务器给集成测试用，端到端验证握手、
`tools/list`、只读标注与两类调用结果：

```sh
python3 tests/support/mcp_echo_server.py   # echo / write / boom
cargo test -p zeroth-mcp
```

## 已知边界

- 不实现 MCP 的 sampling、roots、elicitation 等服务器→客户端回调：
  握手时只声明 `tools` 能力，服务器发来的非应答请求一律回
  `Method not found`。
- stdio 连接不会在服务器挂掉后自动重连：那次调用以错误文本收场，
  下一次调用还是失败，`/mcp` 里能看到状态。
- 配置文件支持的键只有上面列出的那些；`type: "sse"`（旧 HTTP+SSE
  双端点传输）不在支持范围，写了 `url` 就按 Streamable HTTP 处理。

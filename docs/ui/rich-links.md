# 富链接：路径链接、独立 URL 行与抓取预览的取舍

这一页记"模型回复里的链接如何变得可用"，被 `assistant.rs`、`conversation.rs`、
`message.rs`、`link_line.rs`、`web_fetch.rs`、theme 与
`docs/research/harness-network-security.md` 引用。基础机制（OSC 8、唯一收口点、打开）在
`docs/ui/links.md`。

## 路径策略

`StreamRender` 与 `ContextCache` 各持一份会话的路径显示策略（`set_paths`），
`message_lines_with_paths` 把助手回复里**像路径的 token**变成 `file://` 链接
（按 cwd / home 解析）；字面角色（用户消息）忽略这个策略（`src/tui/bootstrap.rs`、
`src/tui/view.rs`）。

### 整行文件路径

一整行只有路径时（`crates/zeroth-ui/src/ui/link_line.rs` 的 `file_link_line_lines`），
它变成 devicon + 路径行，**整行一个链接**，名字里可以有空格、中文和 emoji。
判定在 `zeroth_text::links::is_file_path_line`：

- 根路径（`/`、`~/`、`./`、`../`）允许空格，但最后一个词要有扩展名，或以 `/`
  结尾；`/usr/bin/env is the command` 这类散文不会被整行吞掉。
- 相对路径必须从行首那个带 `/` 的词开始，首段不含 `.`（`example.com/path`
  仍按主机处理），且最后一个词要有扩展名，或整行无空格的多段路径。
- 目标是绝对 `file://` URI：空格、中文和 emoji 的 UTF-8 字节逐字节
  percent-encode；相对路径按会话 cwd 解析。
- 链接不做存在性检查：目标不存在时点击仍会报 `file not found`，错误里带解析后的
  绝对路径。相对路径的锚是页脚显示的会话 cwd。

## 独立成行的 URL：纯重写，无网络

助手回复中一行如果**只有**一个 URL，就变成一行 `✦ + 品牌字形 + host + 暗色 path` 的
链接行（`link_line.rs`，`docs/brand-icons.md`）。这是**纯重写**：无抓取、无缓存、无网络
请求，host 自己说明链接去向，点击交给终端。

这正是 *The ask* 一节的决定：抓取式预览卡片曾意味着对话里每个独立 URL 都触发一次 HTTP
请求，而那段内容是**模型写的**、不是用户点的；封面还要另下一张图。模型的一段文本因此能
让 harness 对任意主机发请求——一个不在用户控制下的网络出口。预览的信息价值不足以支付
这件事，所以改成文本 + 原生点击。完整评审见
`docs/research/harness-network-security.md`。

`web_fetch` 工具是**用户/模型显式请求**的抓取，与这种隐式预览不是一回事。

## 测试对应

`crates/zeroth-ui/src/ui/tests/inline.rs`、`tests/tool.rs`；
`scripts/smoke/phases/113-filelink.sh`。

# `share`：把 HTML 页面发布成链接（模型工具，设计稿）

状态：**设计稿，未实现**。后端设计见
[`docs/integrations/cloudflare-share.md`](../integrations/cloudflare-share.md)。

## 目的与边界

让模型在一个一次性 HTML 文件已经生成、且用户明确想要“看”或“发给别人”时，
把它发布成一个短链接。它不是 `/share` 命令，也不进 `/export` 页面——用户不能
直接调用它；只有模型在工具循环里能调用，并且每次发布都要过一次确认。

这样划边界的原因：

- 发布是**把本机内容送出机器**，和 `web_fetch` 同级，不能在用户不知情时发生；
- 它不是日常操作，做成 slash command 会鼓励人把它当文件管理器用；
- 模型最清楚“这一轮的结果是不是一张该被看到的页面”，由它提议、用户批准。

不做的事：不做公开画廊、不做用户账号、不做自定义域名、不做服务端渲染、
不把页面写进会话 rollout。

## 工具 schema

```json
{
  "name": "share",
  "description": "Publish a self-contained HTML file as an unlisted link. Use only when the user asks to share a page or a link. Never include secrets. The link expires in 7 days.",
  "parameters": {
    "type": "object",
    "properties": {
      "file_path": { "type": "string", "description": "the absolute path to the .html file" },
      "title": { "type": "string", "description": "a short title shown above the page" },
      "expires_in_days": { "type": "integer", "minimum": 1, "maximum": 7 }
    },
    "required": ["file_path", "title"]
  }
}
```

- `file_path`：必须是工作目录内的 `.html` 普通文件；拒绝 `..`、符号链接逃逸、
  设备文件，以及工作目录外的路径。
- `title`：1–120 个字符，去掉控制字符；只用于页面标题，不进 URL。
- `expires_in_days`：默认 7，上限 7；后端按 KV 的 `expirationTtl` 执行。
- 返回：`{"url": "...", "expires_at": "...", "id": "..."}`；失败只返回一行
  可读原因，模型不应该在同一轮反复重试。

## 工具什么时候出现

只有同时配置了下面两个东西，`share` 才进入模型的可调用工具表；否则它**不出现**，
而不是出现后报“未配置”：

- `ZEROTH_SHARE_BASE`：例如 `https://share.zeroth.yxxbc.bid`；
- `ZEROTH_SHARE_TOKEN`：部署时生成的安装级 token，只放在环境变量或 0600 文件里。

这样默认构建没有网络发布面。测试用本地 Worker 时，把 base 指向
`http://127.0.0.1:<port>`。

## 确认与权限

发布属于“网络写出”，比写本地文件高一档：

- 默认（`manual` / `edit` / `auto`）每次都弹确认；`master` 也弹，除非显式设置
  `ZEROTH_SHARE_AUTO=1`（CI 用）。
- 确认框必须展示：目标 host、文件名与大小、`title`、可见性（v1 只有 unlisted）、
  过期时间、是否发现疑似密钥（见下）。默认动作是**取消**。
- 用户拒绝后，工具结果写 `denied by user`，不自动换目标、不重试。
- 模型不能把 `share` 当作“保存文件”的替代；本地保存仍走 `write` / `/export`。

## 内容规则

v1 只接受**自包含**页面：

- 允许：内联 `<style>`、内联 `<script>`、`data:` 图片、内联 SVG、`<a href>` 外链；
- 拒绝：`<script src>`、`<link rel=stylesheet>` 指向外部源、`<iframe>`、
  `<form>`、`<base>`、`meta http-equiv=refresh`；这些会把页面变成第三方内容的
  容器，或绕过沙箱。
- 大小上限 1 MiB（后端 2 MiB 留余量）；超过时返回 `413` 的本地提示，不上传。
- 编码必须是 UTF-8；二进制或无法按 UTF-8 解码的文件拒绝。

发布前做一次**高置信度密钥扫描**（不追求全，只拦确定会出事的东西）：

- PEM 私钥头、`sk-` / `sk-ant-` / `ghp_` / `github_pat_` / `AKIA` / `xoxb-`；
- `.env` 形状的整行 `KEY=...`，且键名像 secret；
- 命中即拒绝，并把命中的**行号与模式名**（不返回值本身）交给模型，让它先删。

扫描是最后一道闸，不是许可：模型在生成页面时就必须遵守“不把 key 写进页面”。

## 结果与本地记录

- 工具结果只把 URL、过期时间、id 交给模型；页面正文、token、删除凭据都不进
  rollout、日志或工具输出。
- 本地 `{config_home}/share.json`（0600）记 `{id, url, expires_at, delete_token}`，
  供用户之后删除；不记页面内容。
- 发布失败时只保留状态码与一行原因；不落盘正文。

## 频率

工具侧先限一次，后端再限一次（后端数字见集成文档）：

| 限制 | 值 | 原因 |
| --- | --- | --- |
| 单轮调用 | 5 次 | 防止模型在一个循环里连续重发 |
| 每小时 | 20 次 | 人的分享节奏远低于此 |
| 冷却 | 429 后 60 s | 后端说等多久就等多久 |
| 同一文件 | 内容哈希相同且 5 分钟内已发过 | 直接返回旧链接，不重复写 KV |

`share.json` 里同一 id 的重复发布是**新版本**，不是新页面；版本上限 50。

## 失败提示

| 情况 | 模型看到 |
| --- | --- |
| 未配置 | 工具不出现 |
| 路径越界 / 非 HTML / 过大 | 一行本地拒绝，不上传 |
| 命中密钥模式 | `secret-looking value at line N (pattern)` |
| 401 | `share token rejected; rotate ZEROTH_SHARE_TOKEN` |
| 413 | `page too large (limit 1 MiB)` |
| 429 | `rate limited; retry after N s` |
| 5xx | `share backend unavailable; page kept locally` |

## 测试

- 纯逻辑：路径解析、大小、UTF-8、HTML 规则、密钥模式、标题清洗（单测）。
- 工具层：未配置时不出现；确认被拒不上传；相同哈希去重；429 不重试。
- 后端：本地 `wrangler dev` / miniflare，覆盖 201、404、413、429、过期与删除。
- smoke：一个不联网的桩 Worker，验证“确认 → 链接 → 删除”与 rollout 不含正文。
- CI 不打真实 Cloudflare；真实域名只在手动验收时使用。

## 实现顺序

1. 文档与后端接口冻结（本页 + 集成页）。
2. 本地 Worker + KV，跑通 `POST/GET/DELETE` 与过期。
3. 工具层：路径/内容校验、确认、频率、错误映射。
4. 手动验收：一个自包含页面、一次拒绝、一次过期、一次删除。
5. 之后再讨论公开可见性、自定义域名和内容审核；v1 不做。

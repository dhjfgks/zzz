# Cloudflare 分享后端：Worker + KV/R2（设计稿）

状态：**设计稿，未部署、未写代码**。工具侧的行为见
[`docs/tools/share.md`](../tools/share.md)。这一页只回答后端怎么放、怎么删、
怎么防滥用，以及频率上限从哪里来。

## 目标与非目标

目标：给 zeroth 的 `share` 工具一个**只接受安装级 token、只存自包含 HTML、
7 天自动过期、可立即删除**的短链接服务。

非目标：用户账号、公开画廊、自定义域名、服务端渲染、页面编辑、访问统计、
按页面设置密码。v1 只有“知道链接就能看”的 unlisted 页面。

## 拓扑

```text
zeroth (share 工具)
  │  POST /v1/pages   Authorization: Bearer <install token>
  ▼
share.zeroth.yxxbc.bid  (Cloudflare Worker)
  │
  ├── KV  page:<id>    HTML 正文（v1；2 MiB 以内，KV 单值上限足够）
  ├── KV  meta:<id>    title / 时间 / 大小 / sha256 / delete hash / visibility
  └── KV  quota:…      频率计数（近似；严格计数见“频率”）
        │
        └── GET /p/<id>  → text/html; charset=utf-8
```

v1 **不接 R2**：页面上限 2 MiB，KV 单值上限远高于它，少一个绑定少一处生命周期。
R2 留给两种情况：以后允许更大的页面，或需要保留不可变版本；届时 KV 只放元数据
和当前指针，R2 放正文，并用 R2 的 7 天生命周期规则清理。

## HTTP 接口

### `POST /v1/pages`

```http
Authorization: Bearer zsh_...
Content-Type: application/json

{
  "html": "<!DOCTYPE html>...",
  "title": "GOAT 实测记录",
  "expires_in_days": 7
}
```

- 201：`{"id":"...","url":"https://share.zeroth.yxxbc.bid/p/<id>","expires_at":"..."}`
- 400：JSON 不合法、`title` 为空/过长、`html` 不是 UTF-8 或不是 HTML。
- 401：token 缺失/撤销。
- 413：正文超过 2 MiB。
- 429：频率上限；带 `Retry-After`。
- 503：KV 写失败；不返回半截成功。

`expires_in_days` 只能是 1–7；缺省 7。发布成功即写
`page:<id>` 与 `meta:<id>`，两者都设 `expirationTtl`；返回的 `expires_at`
由 Worker 计算，不信任客户端时间。

### `GET /p/:id`

- 200：`text/html; charset=utf-8`，正文原样；响应头见“安全响应头”。
- 404：不存在、已过期、已删除。没有目录列表，没有枚举接口。

### `DELETE /v1/pages/:id`

```http
Authorization: Bearer <delete token>   # 发布时返回一次，客户端只存哈希
```

- 204：已删除（重复删除也返回 204）。
- 401/404：删除凭据不对或页面不存在。
- 删除同时清 `page:<id>`、`meta:<id>` 和版本计数；KV 的全球一致有延迟，
  页面最多再存活几十秒。

### `GET /health`

只返回 `{"ok": true}` 与版本号；不读 KV。

## KV 结构

| Key | Value | TTL |
| --- | --- | --- |
| `page:<id>` | HTML 正文（UTF-8） | `expires_in_days`，最多 604800 s |
| `meta:<id>` | `{title, created_at, expires_at, size, sha256, visibility, delete_hash, versions}` | 同上 |
| `token:<sha256(token)>` | `{label, created_at, active}` | 不过期；撤销靠删 key |
| `quota:<tokenHash>:<YYYYMMDD>` | 当日发布计数 | 48 h |
| `quota:ip:<hash>:<YYYYMMDDHH>` | 小时计数（近似） | 2 h |

- `id` 是 16 字节随机数的 base64url（128 bit），不是自增、不含标题。
- `delete_hash` 是删除 token 的 SHA-256；删除 token 本身只在 201 响应里出现一次。
- 同一 id 重新发布：覆盖 `page` / `meta`，`versions` 加 1；超过 50 次拒绝。
- KV 是最终一致的；删除和过期在边缘可能晚几十秒生效，这是 v1 接受的代价。

## 安全响应头

每个 HTML 响应都带：

```text
Content-Type: text/html; charset=utf-8
Content-Security-Policy:
  sandbox allow-scripts;
  default-src 'none';
  img-src data:;
  style-src 'unsafe-inline';
  script-src 'unsafe-inline';
  font-src data:;
  connect-src 'none';
  form-action 'none';
  base-uri 'none'
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
X-Robots-Tag: noindex, nofollow, noarchive
Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=()
Cross-Origin-Resource-Policy: same-origin
Cache-Control: no-store
```

- `sandbox` 不带 `allow-same-origin`：脚本在**不透明源**里跑，拿不到 cookie、
  localStorage，也碰不到主站。页面需要脚本时仍能运行。
- v1 只允许内联资源；外部 `<script src>` / 样式表在工具侧就被拒绝。以后要放开，
  必须同时改 CSP 和工具校验，不能只改一边。
- `no-store` 是为了删除即时生效；代价是每次访问都读 KV。个人规模下
  100k 读/天的免费额度足够，流量上来再评估短缓存。

## 认证与密钥

- 安装 token：`zsh_` + 32 字节随机数；部署时用
  `wrangler secret put SHARE_TOKEN_SHA256` 存它的 SHA-256，Worker 只做常量时间比较。
- token 可以有多条（`token:<hash>`），用于轮换：先加新、再删旧。
- 删除 token：每页独立，32 字节；Worker 只存 SHA-256。
- token 不进 URL、不进日志、不进页面；客户端从环境变量或 0600 文件读。
- 撤销：删 `token:<hash>`；已发布页面不受影响，仍可用删除 token 或等过期。

## 威胁模型

| 威胁 | 缓解 | 残余风险 |
| --- | --- | --- |
| 钓鱼/恶意页面 | 只接受安装 token（不是公开上传）；unlisted；7 天过期；`noindex`；无自定义域名 | 拿到 token 的人仍可发布恶意页；需要人工 takedown |
| 页面里的 XSS 打到主站 | 独立源 `share.zeroth.yxxbc.bid`；CSP `sandbox`；无 cookie、无 `allow-same-origin` | 同一分享源上的页面之间理论隔离；不要在该源放任何凭据 |
| 密钥被写进页面 | 工具侧高置信度扫描 + 用户确认；Worker 不记录正文 | 扫描有漏报；模型仍可能生成含密钥的页面，确认框是最后一道 |
| token 泄露 | 0600/环境变量；哈希存储；轮换；按 token 配额 | 泄露期间可发布；监控每日计数并撤销 |
| slug 枚举 | 128 bit 随机；404 不区分不存在/过期 | 链接一旦被转发就无法收回，只能删除 |
| DoS / 刷 KV | 2 MiB 上限；请求超时；per-token/per-IP 频率；KV 配额；429 | KV 最终一致，计数是近似的 |
| 日志泄露内容 | Worker 只记状态码、大小、耗时、token 标签；不记正文、标题原文 | Cloudflare 边缘仍会看到请求；部署时关闭不必要的日志 |
| 删除不彻底 | 删 KV + 过期 TTL + 无缓存 | KV 全球一致延迟几十秒 |

## 频率与免费额度

设计上限（Worker 执行）：

| 维度 | 上限 | 说明 |
| --- | --- | --- |
| 单 token 发布 | 20 次/分钟，500 次/天 | 人的分享节奏远低于此 |
| 单 IP 发布 | 30 次/分钟 | 防脚本；IP 只存哈希 |
| 单 IP 读取 | 120 次/分钟 | 防抓取 |
| 单 token 活跃页面 | 200 | 与 Command Code artifacts 的量级一致 |
| 单页面版本 | 50 | 重新发布算版本 |
| 正文 | 2 MiB | 工具侧更严：1 MiB |
| 全局发布 | 500 次/天 | 给免费 KV 的 1000 写/天留一半余量 |

Cloudflare 免费额度（**部署前以当前价格页复核**，这里只用来定上限）：

| 产品 | 免费额度 | 对本设计的影响 |
| --- | --- | --- |
| Workers | 100,000 请求/天，10 ms CPU/次 | 读请求是主要消耗；`no-store` 下 1 次访问 = 1 次 Worker + 1 次 KV 读 |
| KV | 100,000 读/天，1,000 写/天，1 GB | 发布是写：500/天留一半余量；正文 2 MiB × 200 页 ≈ 400 MB |
| R2（v1 不用） | 10 GB-月，1M Class A，10M Class B | 以后放大页面或保留版本时启用；配 7 天生命周期 |

计数实现：

- v1 用 KV 计数，接受最终一致；同一秒的并发可能略微超限。
- 需要严格上限时换 Durable Object（每 token 一个），或 Cloudflare Rate Limiting
  规则；这会把“免费、零状态”换成“有状态、要计费”，所以先不做。
- 429 必须带 `Retry-After`，工具侧按它退避；不要在同一轮重试。

## 生命周期

- 发布：`expires_at = now + min(max(expires_in_days,1),7)`；KV TTL 同步。
- 重新发布同一 id：覆盖正文与元数据，版本 +1，TTL 重新计算。
- 删除：删两个 key；之后 GET 立即 404（在本边缘），其他边缘最多延迟几十秒。
- 过期：KV 自动删；GET 404；无需定时任务。
- 备份：不做。页面是临时产物，源文件在用户机器上。

## 部署与测试

建议目录（未创建）：

```text
share/
  worker/src/index.ts      # 路由、鉴权、KV、响应头
  worker/src/limits.ts     # 频率与大小
  worker/test/*.test.ts    # miniflare / vitest
  wrangler.toml            # route = share.zeroth.yxxbc.bid/*
  README.md
```

- 绑定：`SHARE_KV`；secret `SHARE_TOKEN_SHA256`；变量 `SHARE_BASE_URL`。
- 本地：`wrangler dev --local`，不碰真实 KV；测试用 miniflare 的内存 KV。
- CI：单测 + 本地集成；PR 不部署。部署走单独的 workflow，手动触发或打 tag。
- 验收：发布 → 打开 → 删除 → 404；过期（把 TTL 改成 10 秒的测试配置）；
  401/413/429；响应头逐项断言；rollout 与日志里没有正文。

## 未决问题

- 是否允许 public（可被搜索引擎索引）？v1 只有 unlisted + `noindex`。
- 内容审核与 takedown：没有自动审核；需要一个滥用联系地址和人工删除流程。
- 严格频率：KV 近似够不够？并发脚本可能绕过；需要时再上 Durable Object。
- 私有链接：是否要“只有持有删除 token 的人能看”？那会把分享变成账号系统，v1 不做。
- R2 的启用阈值：页面超过 2 MiB 或需要保留 50 个版本时再评估。
- 是否记录访问次数：v1 不记录，避免把分享页变成分析产品。

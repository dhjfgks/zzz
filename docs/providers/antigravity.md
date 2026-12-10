# Antigravity（Google）：protobuf wire 的传输错误措辞

Antigravity 是订阅型 provider，在 `providers.toml` 里用专门的 wire 名
（`cloud_code`）与认证方案（`google_antigravity`）。它归在 `/login` 的"用账号登录"
一组，而不是 key 或本机服务（`docs/providers/local-models.md`）。

这一页在代码里主要被一处引用：`crates/zeroth-providers/src/util.rs` 的
`antigravity_transport_text`。它把 reqwest 的传输失败翻成人能读的一句话——用
reqwest 自己的分类（超时、连接被拒、DNS…），而不是它那多行 debug 形式。
理由写在注释里：**六个词胜过一段话**，当要点只是"你的网络断了"。这个措辞函数
按 provider 归类，长消息由它决定是不是值得展开。

## 测试对应

- `crates/zeroth-providers/src/util.rs` 的传输文本测试；
- `providers.toml` 里 Antigravity 的 block（wire 与 auth 取值）。

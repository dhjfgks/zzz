# 密钥注册表与审批闸门

`zeroth_model::secrets` 提供两个东西：`SecretStore` 保存密钥，`SecretRegistry`
记录**哪些密钥在哪一类调用上被授权**。审批（`crates/zeroth-kernel/src/approval.rs`）
在放行一次带凭据的调用前先问注册表，而不是自己管密钥文本。测试锚点在
`crates/zeroth-kernel/src/approval.rs` 的 `secret_registry()` 助手（"===== 密钥
=====" 段）。

## 为什么分开

- **store** 管值：从 `~/.zeroth/.env`、系统 keychain 或 provider 配置读来的凭据，
  按 provider/别名存放。轮换、登出、掩码都在这里；失败轮换不替换一个读不出来的
  旧存储。
- **registry** 管授权：某个密钥名可以被哪些工具/目的使用。审批线程据此决定
  `Approval::Allow` / `Reject`；一个被回收（reap）的等待**永不**放行调用——
  测试 `a reaped wait never allows the call` 钉住这条。

## 与权限的关系

密钥授权是权限闸门的一路输入，不取代它：命令是否要问、工作区 jail、
auto 模式分类器各有自己的判定（`docs/state/permissions.md`）。这里只回答
"这次调用能不能用到这把钥匙"。

## 测试对应

- `crates/zeroth-model/src/secrets.rs` 的 store/registry 单测；
- `crates/zeroth-kernel/src/approval.rs` 的密钥段（审批与回收等待）。

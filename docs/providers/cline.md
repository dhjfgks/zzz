# Cline：粘贴 key 时的 401 措辞

Cline 是用户粘贴自己 key 的 provider（`docs/providers/chatgpt.md` 的 key 解析规则）。
线上 API 对错误 key 返回的 401 是**面向 Cline 自家客户端**的措辞，形如
`"Unauthorized: Please make sure you're using the latest version of Cline and
re-authenticate your Cline account."`。在用户把自己的 key 粘进 Zeroth 的场景里，
这句话具有误导性——它实际上说的是密钥本身有问题。

所以失败提示按"是不是 Cline 的 base + 认证方案是不是 ApiKey"判断，把这类 401
改写成指向 key 本身的话（`wires.rs` 的 `generic_explain` → `crate::advice::cline_advice`）。
这是 wire 注册表的失败建议默认值之一，不需要每个 wire 各写一遍。

## 测试对应

`crates/zeroth-providers/src/openai/tests.rs` 的
`a_pasted_cline_key_s_refusal_is_explained_as_the_key`。

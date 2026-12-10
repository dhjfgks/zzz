# Ctrl+R 反向历史搜索

Ctrl+R 在页脚位置拉开一行 `reverse-i-search` 搜索行，按查询词在跨会话输入历史里
往回找（`docs/input/input-history.md` 的同一份数据）。实现在
`crates/zeroth-app/src/app/input_history.rs` 的 `HistorySearch`。

## 交互

- 再按一次 Ctrl+R → 跳到更旧的一条匹配；
- 输入时，最新匹配项**预览在输入框里**，命中的查询片段高亮；
- Enter 接受，Esc 取消；
- 搜索行占用的页脚槽位：只要搜索开着就返回 1 行，**即使没有会话信息注入**——
  搜索期间不可能有 band 开着（`crates/zeroth-ui/src/ui/footer.rs` 的 `footer_rows`）。

它和 ambient footer、`!command` shell 模式、Esc-Esc 回溯提示、花名册选中的提示
共用同一个槽位：`live.rs` 只在没有 band 打开时画会话上下文 footer，这些状态各自
接管那一行（`docs/ui/footer.md`、`docs/input/shell-command.md`）。主题色在
`crates/zeroth-ui/src/ui/theme/chrome.rs`：查询文本与接受/取消提示键用青色。

## 测试对应

- `crates/zeroth-ui/src/ui/tests/mod.rs` 的搜索行测试；
- `scripts/smoke/phases/018-search.sh`（造一条已提交回合 + 一条被 Ctrl+C 清掉的
  草稿，验证搜索行、预览、再按跳更旧、Enter 接受）。

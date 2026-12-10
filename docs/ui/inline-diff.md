# 内联 diff 的字符级精修

`crates/zeroth-ui/src/ui/inline_diff.rs`、`file_cell.rs`、`theme/tools.rs` 引用这一页
（`docs/ui/inline-diff.md`）：把 diff 单元格里成对的 `-`/`+` 行细化到**字符级**，
标出改动行里真正变成哪些字符。

## 纯函数，从渲染后的正文反推

`inline_diff` 模块不知道终端、样式或 `ToolCall`。它把解析后的 diff 正文行 `(sign, text)`
映射成每行**实际变化**的字节区间，再由 `file_cell` 染成更亮的色调。

放在这里而不是挨着 `llm::tools` 的行级 `diff_lines`，正是**模型可见输出逐字节不变**的原因：
细化是从渲染后的正文反推的，所以这个功能出现之前录下的 rollout 上同样会亮起来——不需要
重跑模型，也不改协议。

## 两层底色

- 行自己的 `bg` 垫在一切之下：新增行深绿底、删除行深红底（文字变暗），回答**这一行变了**；
- 变更区间抬到更亮的 `mark_bg` 上并加粗，回答**这里**变了，且只覆盖真正不同的字节。

`row_segments` 按 `changed` 字节区间切开一行语法片段，在字符边界处截断
（`is_char_boundary`）。带编号行是"标记 + 正文"，其它行打断连续段（`refine_row`）。
未精修行为空区间，渲染与以前完全一样。主题在 `ui::palette`：`diff_add_bg` /
`diff_del_bg` / `diff_add_mark_bg`（`docs/ui/theme.md`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/inline_diff.rs`、`tests/tool.rs`、`tests/permission_view.rs`。

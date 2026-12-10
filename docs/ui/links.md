# 可点击链接：OSC 8 载体、唯一收口点与打开

这一页是链接的总说明，被 30 处引用（`crates/zeroth-text/src/links.rs`、`src/term.rs`、
`src/open.rs`、`crates/zeroth-ui` 多处、`docs/brand-icons.md`、
`docs/research/harness-network-security.md`）。富链接（预览卡片的取舍）见
`docs/ui/rich-links.md`。

## 组成

- **裸 URL 检测 + URL interner**：`crates/zeroth-text/src/links.rs`；
- **每单元格载体**：链接驻留 id 藏在 `underline_color` 里——它不是装饰，而是 OSC 8 的
  载体，所以测试比较一行的样式时必须带上这个字段，否则"批量与流式在链接驻留上的分歧"
  会漏过去（`tests/live_openrouter.rs` 的 `RowStyle`）；
- **OSC 8 分帧**：换行的 URL 要能完整打开，由终端侧统一包裹
  （`src/term.rs` 的 `send_cells`）。

## 唯一收口点

`send_cells` 是**每个写单元格路径都要经过**的地方：scrollback 提交 + reflow（`emit_lines`）、
live-region 绘制（paint_all / diff）、alt-screen overlay（`draw_overlay`）。因此链接在其单元格
被绘制的**任何地方**保持可点击，且 id 载体在终端可能把它显示为真实下划线颜色之前**总是**
被剥离（`visible_cells` 规则）——漏掉一条路径，这个 bug 就只在该视图里存活。未标记的连续段
原样通过。

开关 `ZEROTH_HYPERLINKS`（`init` 时读，默认开）控制是否写 OSC 8 转义；关闭时仍剥离载体。

## 打开链接：`file://` 的陷阱

`src/open.rs` 把链接交给桌面：分类纯目标（`file://` → 解码后的**路径**），再走 opener 链，
失败要报告而不是静默。scheme-handler 的陷阱就在这里——不能把 `file://` 当一般 scheme 直接
递给 opener（`src/lib.rs` 的模块文档）。

## 测试对应

- `crates/zeroth-text/src/links.rs`、`src/open.rs` 的纯分类测试；
- `scripts/smoke/phases/087-links.sh`、`113-filelink.sh`、`166-opener.sh`；
- 隐私评审见 `docs/research/harness-network-security.md`。

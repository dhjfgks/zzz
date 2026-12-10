# `/skin`：主题切换与缓存的指纹

`crates/zeroth-ui/src/ui/tests/footer.rs` 的 `the_queued_memo_rebuilds_when_the_theme_changes`
引用这一页（`docs/ui/skin.md`）。

## 一条缓存不变量

待处理消息（queued）那几行是带样式的 user bubble，所以它的**备忘录指纹携带当前
skin**。一次 `/skin` 切换必须让那几行重画，而不是继续端出旧调色板里的行。
`palette_of` / `with_theme` 提供按主题解析的颜色，渲染器仍是输入的纯函数。

这条规则是更大一类问题的实例：任何缓存了"带样式的行"的地方，指纹都必须包含主题。
footer 的其它段、tool cell 等同样按 palette role 取色，不写死颜色
（`docs/brand-icons.md` 的 tone）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/footer.rs` 的
`the_queued_memo_rebuilds_when_the_theme_changes`。

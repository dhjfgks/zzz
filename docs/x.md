# 关于这个路径：它是测试夹具，不是真文档

`docs/x.md` 在仓库里被引用，但那不是一篇需要阅读的文档——它是
`crates/zeroth-text/src/file_search.rs` 单元测试里的一个**假文件名**。

## 出处

文件搜索的测试构造一棵假目录树来验证广度优先遍历、目录/文件排序与截断顺序，
其中的条目写成 `"docs/"`、`"docs/x.md"`、`"src/main.rs"`、`"Cargo.toml"` 这样的字符串
（`file_search.rs` 的期望序列断言）。`docs/x.md` 只是这棵假树里的一个叶子。

## 为什么这里有一页

`scripts/docs_audit.py` 按正则找代码里出现的 `docs/….md` 路径，再检查文件是否存在。
夹具字符串也命中了这条规则，于是它被报成"引用了但不存在"。这一页让审计兑现，同时
说清楚它**不是**任何功能的说明——不必从这里找行为，行为在
`crates/zeroth-text/src/file_search.rs` 与 `docs/input/file-search.md`。

## 测试对应

`crates/zeroth-text/src/file_search.rs` 的遍历/排序测试。

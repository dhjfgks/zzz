# 关于这个路径：它是文件选择器测试里的假文件

`docs/notes.md` 在仓库里被引用，但它是 `crates/zeroth-app/src/app/tests/file_picker.rs`
里的一个**假路径字符串**，不是一篇文档。

## 出处

测试 `accepting_a_path_with_spaces_quotes_it`  simulates 用户输入 `@my`，把文件匹配结果
设成一个带空格的路径 `"my docs/notes.md"`，然后断言 Enter 把带引号的路径插进草稿：

```rust
assert_eq!(app.editor.input.text(), "\"my docs/notes.md\" ");
```

这条断言钉住的是**带空格路径要被加引号**（`docs/input/file-search.md` 的选择器行为），
`docs/notes.md` 只是那个假路径的尾部。

## 为什么这里有一页

`scripts/docs_audit.py` 用正则找代码里的 `docs/….md` 并核对文件是否存在，夹具字符串也
命中了。这一页让审计兑现，同时说明它不是任何功能的说明——真正的契约在
`crates/zeroth-app/src/app/tests/file_picker.rs`，功能说明在
`docs/input/file-search.md`。

## 测试对应

`crates/zeroth-app/src/app/tests/file_picker.rs` 的
`accepting_a_path_with_spaces_quotes_it`。

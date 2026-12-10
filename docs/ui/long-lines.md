# 长行：折行、显示行计数与文件单元格的十行窗口

这一页被 wrap、file_cell、tool、assistant、hook_cell、classifier 与三个 smoke 相位引用
（`docs/ui/long-lines.md`）。核心规则：**一切按折行后的显示行**，不是源行。

## 为什么要按显示行

一条 2 KB 的日志行在 120 列下是十几行，从前被数成"1 行"，于是流式窗口的 `+N lines`
少报、窗口里塞进比预算多得多的内容（`docs/ui/tool-streaming.md`）。长行**按词折行、保留
空格**（`wrap_output`，与已完成的 peek 和 Ctrl+O 共用一个折行器），不裁剪。计数只为窗口
里的行走折行，跳过的行只数不建。

## 文件单元格：§7 与 §8

带编号的 read/write/edit 单元格：

- **§7**：从前每行在三行处裁断、第三行末尾放 `…`，一段文字、一个 HTML 标签或一个字符串
  字面量在流式时丢了尾巴、提交后仍丢。现在只要十行 peek 放得下，一行就显示到末尾；只有
  需要超过十行的才在哪一行截断（`scripts/smoke/phases/138b-writelongline.sh`）。
- **§8**：peek 封顶十行——一个第四行装着整份压缩样式表的文件，会把那一行画成上百行，
  下面还挂着 `… +6 lines`。现在第十行处切断（`138c-writeminified.sh`）。
- 比流式 write 的十行窗口更高的行会**滚动通过**，不是被截断。

续行缩进到正文列下并保留底色；长内容折行（`code_content_rows`）。

## `!` shell 单元格不折叠

用户跑 `!` 命令就是为了读它打印什么，所以输出什么形状都画满所有需要的行——没有
`… +N lines (ctrl+o to expand)` 提示。折叠只属于模型的 `bash` 单元格
（`docs/input/shell-command.md`、`scripts/smoke/phases/092-longline.sh`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/wrap.rs`、`tests/file_cell.rs`、`tests/assistant.rs`、
`tests/tool.rs`；`scripts/smoke/phases/092-longline.sh`、`138b-writelongline.sh`、
`138c-writeminified.sh`。

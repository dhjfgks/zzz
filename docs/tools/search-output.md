# 搜索输出：路径是 JSON 字符串

`glob` 与 `grep` 的模型可见输出里，**每个路径都是一个 JSON 字符串**：

```text
"src/main.rs":12:fn main() {}
"a\nb.rs":4:needle
```

glob 是每行一个 JSON 字符串。这样换行、回车、冒号、tab、引号和反斜杠都不会
把一条记录拆成两条，也不会让文件名伪造 `file:line:` 前缀。和裸 `path:line:text`
相比，26 条命中的 token 成本只高几个百分点；JSON 对象格式则显著更贵，并且长
结果容易撞上模型的输出上限（实验见 `experiments/search-format/report.md`）。

## 内部读取

- `rg --files --null`：NUL 分隔的路径；`null_paths` 解析，路径里的换行不会被
  当成行边界。
- `rg --null`（grep）：每条记录是 `path\0line:text\n`；`null_grep_rows` 先找
  NUL 再找换行。带 context 时加 `--no-group-separator`，不产生 `--` 分隔行。
- 原生 walker 兜底：路径本来就以 `String` 在内存里，输出时统一
  `zeroth_tools::quote_search_path`。
- 截断提示行（`… (N total matches…)`）不是路径，保持原样。

## UI 与旧输出

`crates/zeroth-ui/src/ui/search.rs` 用 `zeroth_tools::split_quoted_path` 解出路径
再显示，所以终端里看到的是**不带引号**的真实路径，文件链接也指向真实路径。
旧 rollout / 旧工具输出仍是未引用的 `path:line:text`，解析器保留兼容路径。

`grep`/`glob` 工具与 shell 里的 `rg`/`grep` 共用这套解析；工具描述里写明了
“decode the path before read”。

## 文件名与 shell

- 文件名以 `-` 开头时，在 shell 里写成 `./-name` 或把 `--` 放在操作数前；
  `prompts/zeroth.md` 写了这条。
- macOS 的 APFS 把名字存成 NFD；`glob_match` 在 macOS 上把 pattern 和路径都
  做 NFC 再比较，和 `read`/`open` 的文件系统语义一致。Linux 保持字节语义。

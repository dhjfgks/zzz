# 工作区 crate：谁提供什么

`crates/` 下的分层 crate 与根包 `src/` 不冲突，但包选择会冲突——不带
`--workspace` / `-p` 的 cargo 只选中根包（`default-members = ["."]`）。这一页被
各 crate 的 `lib.rs` 与 `src/lib.rs` 的门面引用。

## 分层

- **词汇层**：`zeroth-model`（数据形状、types、limits、paths、catalog）、`zeroth-state`
  （tokens、tasks、history、i18n、reminder、steer、brand）、`zeroth-kernel`、
  `zeroth-ipc`——只有形状与协议。
- **纯逻辑层**：`zeroth-text`（file_search、fileicon、frame、highlight、links、
  markdown、paste、textarea）、`zeroth-fs`（frontmatter、fsutil、git_diff、project_doc、
  read_only、scratchpad、workdir）、`zeroth-app`（纯会话状态机）、`zeroth-context`、
  `zeroth-ui`（纯渲染）、`zeroth-web`。
- **边界层**：`zeroth-host`（网络、时钟、环境、updater、herdr）——允许碰网络/时钟/
  环境。保持这条缝明确，让桌面 shell 能嵌入 `zeroth-app` 而不继承 updater，也让
  `zeroth-app` 远离 provider 网关（`crates/zeroth-host/src/lib.rs`）。
- **provider**：`zeroth-providers`（wire、auth、models、config）、`zeroth-media`、
  `zeroth-runtime`（子进程/pty）、`zeroth-tools*`。

## 根门面怎么 re-export

`src/lib.rs` 把各 crate 的模块按名 re-export，例如：

```rust
pub use zeroth_text::{file_search, fileicon, frame, highlight, links, markdown, paste, textarea};
pub use zeroth_fs::{frontmatter, fsutil, git_diff, project_doc, read_only, scratchpad, workdir};
pub use zeroth_state::{brand, history, i18n, reminder, steer, tasks, tokens};
```

这些 re-export 让外部看到稳定的 `zeroth::*` 形状，而实现可以搬进 crate。哪个导出
被删、或条目挪走却没更新门面，`tests/api_surface.rs` 会编译失败
（`docs/architecture/module-layout.md`）。

## 一条具体的分层理由

`ToolCallRequest.arguments` 是模型发出的原始 JSON 字符串，按工具逐个解析；它放在
`zeroth-model` 里，好让 provider 能交回一个解析过的调用而不依赖工具执行器
（`crates/zeroth-model/src/tools.rs`）。这类"放这里而不是那里"的判断在每层的模块文档里。

## 测试对应

`tests/api_surface.rs`、`tests/crate_boundaries.rs`。

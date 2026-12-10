# 会话临时目录：后台输出与图片缓存

**新会话不再创建或宣告 agent scratchpad。** 保留这页是因为保存的旧对话里还含有
scratchpad 路径，界面要能渲染它们。

## 目录布局

每个用户、每个会话一个根：`{temp}/zeroth-{uid}/{session}`，其中 uid 与 session id
来自边界（`host::process_uid` / `session_id`），布局本身由纯函数
`scratchpad::session_root` 决定。`TMPDIR` 会让整棵树搬家——`std::env::temp_dir`
认它（`src/tui/config.rs`）。

根下面有两个命名叶子：`tasks/`，后台 shell 把中间输出 tee 到这里；以及图片缓存。
**没有 `scratchpad/` 目录了**——它从前在第一帧之前创建，好让系统 prompt 能点名它，
现在已删除（`scripts/smoke/phases/091-scratchpad.sh`）。

## 旧路径的显示识别

`crates/zeroth-fs/src/scratchpad.rs` 里的助手留在那里是**纯**的：判断一个路径是否
**严格位于** root 内部，规则三条、逐条有理由。答案是词法判断、严格，且**不授予
任何权限、不碰文件系统**——只用于显示旧对话里那些路径。历史上它给过
"Allowed in the session scratchpad" 的来源说明（`StreamEvent::ToolNote`），现在
auto 模式的放行说明走分类器（`docs/state/permissions.md`）。

## 测试对应

- `crates/zeroth-fs/src/scratchpad.rs` 的严格包含测试；
- `scripts/smoke/phases/091-scratchpad.sh`（一用户一会话的根，两个命名叶子，且没有
  `scratchpad/`）。

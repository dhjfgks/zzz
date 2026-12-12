# macOS 发布产物：GitHub 的 macOS runner 一起发

本项目的发布只有一个权威：GitHub 上的 Release。Linux 产物在
`ubuntu-latest` 上构建，两个 macOS 产物在 GitHub 的 `macos-15` runner 上
构建；`.github/workflows/release.yml` 把四个目标的构建汇入同一个发布
任务，一次创建 Release 并上传全部归档与合并后的 `SHA256SUMS`，不存在
“先建 Release 再追加”的两段式流程。

## 流程

1. 推 tag `vX.Y.Z` 到 GitHub。Release 工作流先跑 gate：校验版本一致性、
   校验发布脚本，并确认同一提交的 CI 已通过（读 check runs，不重跑）。
2. 四个目标并行构建并各自校验，产物以 artifact 形式汇入发布任务。
3. 发布任务重新校验整套产物、渲染 CHANGELOG 发布说明，调用
   `scripts/release.sh publish` 创建 Release 并上传全部文件。

手动触发（Actions 页 → Release → Run workflow）只演练：构建与校验照常，
但发布步骤是 `--dry-run`，不创建任何 Release。

## 相关文件

- `.github/workflows/release.yml`：gate、四个构建任务、发布与演练。
- `.github/workflows/ci.yml`：tag 所指提交在 main 上的 CI 记录，也是
  gate 判定通过的依据（`scripts/release/gate.sh`）。
- `scripts/release/build.sh`：按宿主机能力拒绝交叉编译；macOS 目标只在
  macOS runner 上构建。
- `scripts/release/release_server.py` 与 `scripts/release/selftest.sh`：
  stand-in GitHub Release API 覆盖创建、冲突拒绝、合并索引与
  `SHA256SUMS` 覆写的真实端到端测试。

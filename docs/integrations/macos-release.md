# macOS 发布产物：GitHub runner → CNB Release

CNB 的 SaaS 构建节点只有 Linux（amd64/arm64），macOS 产物必须在 macOS 机器上编译。本项目的处理方式是：CNB 照常创建 Release 并上传两个 Linux 产物，GitHub Actions 使用 macOS runner 编译两个 macOS 目标，再把它们**追加**到同一个 Release。

## 前提

1. GitHub 上有一个与 CNB `yxxbc/ZZZ` 同步的镜像仓库（同步指定的分支和标签即可）。这个仓库只用于借 macOS runner，代码和 tag 必须与 CNB 一致。
2. 在 CNB 创建一个访问令牌，授权范围只给目标仓库的 `repo-release:rw`，到期时间按需设置。见 [CNB 访问令牌](https://docs.cnb.cool/zh/guide/access-token.html)。
3. 把令牌存为 GitHub 仓库的 Actions secret，名字 `CNB_RELEASE_TOKEN`（Settings → Secrets and variables → Actions）。建议使用私有仓库，只允许可信维护者推送发布标签。
4. 两个流水线用同一个 tag 触发：CNB 的 `tag_push` 发布流水线与 GitHub 镜像仓的 tag push。

## 流程

1. 推 tag `vX.Y.Z` 到 CNB。`tag_push` 流水线校验版本、跑 CI gate、构建 `x86_64-unknown-linux-gnu` 与 `aarch64-unknown-linux-gnu`、创建 Release 并上传，同时写入覆盖这两个产物的 `SHA256SUMS`。
2. 同一 tag 推到 GitHub 镜像仓。`.github/workflows/macos-release.yml` 先在 `macos-15` 上构建：rustup 装好两个 Apple target，`scripts/release.sh build` 分别构建，`verify` 检查架构、布局和 checksum，保存 `macos-release` 产物。独立的 `publish` 任务在 Linux 上下载产物，仅在追加步骤使用密钥，通过 `publish --append` 上传到同一个 Release。
3. 追加过程会下载线上已有的 `SHA256SUMS`，与本地的合并后重新上传。于是安装器从单一文件读到四个平台的校验和，用户只看到一个完整 Release。同名归档一律拒绝覆盖——修 bug 要发新版本。
4. 上传完成后，工作流从公开下载地址回下载，验证校验清单、归档内容，并确认四个平台齐全。相同标签的发布串行执行。

## 权限与补发

未配置 `CNB_RELEASE_TOKEN` 时，构建产物仍可下载，但 `publish` 明确失败。HTTP 401/403 时复查令牌有效期、目标仓库和 `repo-release:rw` 权限。使用 `gh secret list` 只能确认名称，不能证明权限有效。不要把令牌写入仓库或日志。

若尚未上传任何 macOS 归档，配置好密钥后可选择 Re-run failed jobs，只重跑发布步骤。若已有部分归档，先检查附件和索引，不要强制覆盖。

也可以手动补传：GitHub 仓库 Actions 页选 `macOS release` → Run workflow，选择 `main`，填入已存在的 CNB tag。这样使用新发布脚本，二进制仍从原标签构建，无需移动标签。

## 涉及的脚本改动

- `scripts/release.sh publish … --append`：Release 已存在时复用而不报错；追加资产，合并 `SHA256SUMS`。
- `--dry-run --append` 只打印将调用的 API，不需要 token。
- `scripts/release/release_server.py` 与 `scripts/release/selftest.sh`：stand-in CNB Release 服务覆盖追加、冲突拒绝、合并索引的真实端到端测试。

## 未做/注意

- CNB 侧流水线不变，仍是发布权威；GitHub 只补两个 macOS 归档。
- `--append` 不会创建 Release。CNB 尚未创建 Release 或尚未上传索引时，脚本退出码为 75，工作流每 30 秒重试一次，最多等待 15 分钟。超时后先检查 CNB 发布进度，再手动补传。
- 鉴权失败、索引损坏、归档冲突或上传失败不会自动重试。重跑前检查现有附件；脚本只允许替换共享索引，不覆盖已有归档。

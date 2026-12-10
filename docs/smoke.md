# 冒烟套件补遗：读取器可移植性与范围

这是 `docs/ops/smoke.md` 的补充页，被 `scripts/preflight.sh` 与
`scripts/smoke/phases/120-diff.sh` 引用。整套的跑法、相位契约与 helper 词汇在主页。

## BSD 与 GNU 的读取器

套件自己的读取器曾被 BSD `sed` / `grep` 弄错行——改过之后跑
`bash scripts/smoke/selftest.sh` 把两种实现都钉住。`scripts/preflight.sh` 会报当前机器
用的是 GNU 还是 BSD（`sed --version` 能否跑通来判），**这是信息而不是检查**，因为
selftest 对两边都成立。

写相位脚本时按 POSIX 来：确认"什么都没写"用 `cksum`（POSIX），不要用 `sha256sum`
（GNU-only）——`scripts/smoke/phases/120-diff.sh` 的 repo 快照就是这样。

## macOS 的先决条件

- `setsid`：46 个 lib 测试要有自己的终端；macOS 没有，用
  `brew install util-linux` 并把 `/opt/homebrew/opt/util-linux/bin` 放进 PATH。
- `smoke.sh` 需要 bash 4+ 的关联数组；`/bin/bash` 3.2 会报 `declare: -A: invalid option`，
  用 `brew install bash` 后的版本跑。
- `tmux`：套件靠它开相位会话。

`scripts/preflight.sh --smoke` 逐项检查这些。

## 机器负荷

套件开工前调 `load_guard.sh --budget 600`（CI 跳过，`ZEROTH_NO_LOAD_GUARD=1` 可关）。
判据与"什么时候停"见 AGENTS.md §0.4 与 `docs/ops/smoke.md`。

## 测试对应

`bash scripts/smoke/selftest.sh`；`scripts/preflight.sh --smoke`。

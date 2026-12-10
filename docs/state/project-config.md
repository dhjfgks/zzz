# 项目的 `.zeroth` 层与启动信任闸门

仓库可以带一层项目配置——`.zeroth` 目录里的 hooks、skills、agent 定义等。
它们带来攻击面：一份未授信的检出可以在第一帧之前执行代码，或在启动的能力探测
（它会不问就列模型）之前把存好的 key 重定向到别的主机。所以这层配置**先读、后审、
再执行**，由信任闸门决定。安全模型见 `SECURITY.md`，配置评审的界面与流程见
`docs/state/config-review.md`。实现在 `src/tui/trust.rs`、`src/tui/bootstrap.rs`、
`src/tui/config.rs`。

## 关键的不变量

- **工作目录绝不参与 provider 解析**：`./providers.toml` 不读。它可能是不可信的
  检出，里面的 provider 块能在启动探测列模型时把 key 引到别的主机。这正是启动评审
  要挡的事（`src/tui/config.rs`）。用户自己的 provider 层如何叠加见
  `docs/providers/user-providers.md`。
- **项目层只读一次**，在 bootstrap 里、hooks 安装**之前**：用户的 `hooks.json`
  （或 `ZEROTH_HOOKS_FILE`）、项目的 `.zeroth` 层、`trust.json` 各读一次，然后才
  执行用户授信的那些 hook。一个坏掉的 `hooks.json` 故意 noisy——错误不该静默。
- **`~` 永远不是项目**：home 目录按规范路径比较，不会被当成某个项目的配置来源
  （`scripts/smoke/phases/083-review.sh` 用解析后的 cwd 比对，因为 macOS 上
  `mktemp` 给 `/var/…` 而解析名是 `/private/var/…`）。
- **项目文件也进 hook 浏览器**：`Source:` 行会写出项目里那份文件的路径，所以
  用户看得到某条 hook 来自哪里（`src/tui/settings.rs`）。

## 评审与信任记录

`trust.json` 记录按身份授信的项目配置；`/trust` 批准的项目 hook 会留下记录，
换到别的项目不会被误用，旧路径的批准在迁移时能被辨认
（`scripts/smoke/phases/083-review.sh`）。评审面板一次展示所有来源，用户逐条选择。

## 与 memory 的区别

`AGENTS.md` 项目文档是怎么工作的说明，由人写；`.zeroth/memory.md` 是学到的
事实，由代理写；两者的老化方式不同（`docs/state/project-doc.md`、
`docs/architecture/memory.md`）。项目层里的 hooks/skills 属于可执行配置，信任
闸门只管它们，不管普通文档。

## 测试对应

- `crates/zeroth-model/src/hooks/config.rs`、`src/tui/trust.rs`；
- `scripts/smoke/phases/083-review.sh`（启动评审、授信迁移、`~` 非项目）；
- `scripts/smoke/phases/109-perdir.sh`。

# 仓库专属 NPC：呼唤 CodeBuddy

Zeroth 仓库自带一个专属 NPC 角色 CodeBuddy。在 Issue 或 PR 的评论里用它，就能让助手读代码、回答问题，或在开启「替我上班」后代为改代码、提 PR。

## 呼唤格式

用仓库路径加角色名的完整写法：

```text
@yxxbc/ZZZ(CodeBuddy) 帮我看看这个崩溃
```

要点：

- `@` 后是 NPC 所属仓库路径 `yxxbc/ZZZ`，紧跟英文半角括号 `(CodeBuddy)`，中间不留空格。
- 必须是**行首顶格、独占一段**的普通文字。引用块、代码块、列表、表格里的 `@` 不会触发。
- 评论编辑器里输入 `@` 会弹出选择器，选中即可插入正确格式，不必手敲路径。

平台内置的 `@CodeBuddy` 也能用，它是全局系统 NPC；仓库专属的 `@yxxbc/ZZZ(CodeBuddy)` 带本项目的人设与规矩（见 `.cnb/settings.yml` 的角色 `prompt`），两者可以按需要选。

## 让它动手改代码

1. 在 Issue / PR 描述需求，召唤时写清楚要改什么。
2. 评论编辑器右上角打开「替我上班」。不开时助手只读代码、写评论；开了才能写代码、推分支、提 PR。
3. 开启需要仓库开发者及以上权限。

## 配置在哪

- `.cnb/settings.yml` 的 `npc.roles[]` 定义角色名、标语和提示词。
- `.cnb.yml` 的 `CodeBuddy` 顶层 key 定义被 @ 时的事件流水线（`issue.comment@npc` 与 `pull_request.comment@npc`，默认镜像 + `npc:go`）。顶层 key 必须与角色名精确一致。
- 换角色名时两处要一起改；新增角色就在 `npc.roles[]` 加一条，并按角色名加对应的 `.cnb.yml` 顶层 key。

CNB 的 NPC 机制见官方 [NPC 文档](https://docs.cnb.cool/zh/build/npc.md) 与 [NPC 配置](https://docs.cnb.cool/zh/repo/settings-npc.md)。

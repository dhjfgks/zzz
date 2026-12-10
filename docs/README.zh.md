# 文档双语约定（README 的中文孪生页说明）

中文环境的项目说明见仓库根的 `README.md` 与本章；这一页记**双语文档的结构约定**，
CI 的 `docs · zh parity` job 检查它（`.github/workflows/ci.yml`）。

## 结构必须一致，正文可以漂移

每个英文页面与它的 `.zh.md` 孪生页在"翻译不得改动"的内容上必须一致：

- 围栏代码块；
- 行内代码；
- 链接目标；
- 标题层级。

正文各自漂移是可以的，但一个页面的**结构**漂移是同一个 bug——译文的读者读不到原文
的对应段落，而这一点光看译文是看不出来的。CI 的这条检查离线、快速，是唯一强制执行
它的地方；贡献者也能手工跑同一脚本：

```bash
python3 scripts/docs/zh_parity.py <page>
```

## 范围

这套约定覆盖有 `.zh.md` 孪生页的那些文档。像 `docs/smoke.md` 的 Portability 段落里
说明"用 POSIX `cksum` 而不是 GNU-only 的 `sha256sum`"这类平台细节，两种语言都要保留
同一条命令与同一个判断。

## 界面语言是另一件事

这里说的是**文档**的双语，不是 TUI 界面语言——后者由 `ZEROTH_LANG` / locale 决定，见
`docs/research/i18n.md`。安装脚本的收尾文案跟随界面语言（`docs/ops/release.md`）。

## 测试对应

`scripts/docs/zh_parity.py`；CI 的 `docs` job。

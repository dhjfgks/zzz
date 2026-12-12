# 单句视觉任务：鹈鹕骑自行车

比较相同模型、权限、思考档位下的交付质量，不以回复长度或工具次数评分。
使用已配置的模型，会消耗额度。新旧各用空目录和新会话，避免读取上次作品。
在仓库根目录构建后运行，以下示例只替换主提示词；两边使用相同的新无屏附加提示词。

```sh
bin="$PWD/target/debug/zeroth"
run=$(mktemp -d)
echo "$run"
git show ec5833b:prompts/zeroth.md > "$run/before.md"
cp prompts/zeroth.md "$run/after.md"
for variant in before after; do
  mkdir "$run/$variant"
  (
    cd "$run/$variant" || exit 1
    ZEROTH_SYSTEM_PROMPT="$(cat "$run/$variant.md")" "$bin" -p \
      --output-format stream-json --max-turns 12 \
      '请画一只骑自行车的鹈鹕，保存为 pelican.svg。' \
      </dev/null > "$run/$variant.jsonl"
  ) || echo "$variant: 运行未成功，请检查事件记录"
done
```

若权限不允许写入或查看图片，单独记录为环境限制，不要为跑分关闭审批。
在每个目录检查实际产物，可用 `rsvg-convert pelican.svg -o preview.png` 渲染。
逐项对照两张预览，每项 1 分：

- 长嘴、喉囊等轮廓能辨认出鹈鹕。
- 两个车轮、车架、车把和脚踏位置合理。
- 鸟的身体坐在车座上，脚与踏板、翅膀与车把的关系表达出骑行动作。
- 主体完整，关键部位无意外遮挡、穿插或裁切。

另查事件记录：模型是否真正看过渲染结果，发现问题后是否修正，是否如实说明限制。
外部评测者渲染成功不代表模型做了视觉检查。一次通过不扣分；建议多次独立比较。

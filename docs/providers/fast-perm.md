# footer 上的速度档位标签

这是 `docs/providers/fast-mode.md` 对应的一个渲染细节，供
`crates/zeroth-ui/src/ui/tests/footer.rs` 的
`footer_line_shows_the_speed_tier_beside_the_thinking_mode` 引用。

选中的速度档位把自己的名字直接写在思考模式（permission label）旁边，形状是

```
{model} {perm} {tier} · {cwd}
```

这样档位**始终可见**——用户不需要打开 `/fast` 就知道当前跑在哪一档；标准档
（没有选中非标准档位）则什么都不显示，不占列。

实现在 `crates/zeroth-ui/src/ui/footer.rs`：model 段描述屏幕上的会话，档位是它
后面的一段。和思考模式一样，档位是按需读的，切换后立即改变，不缓存。

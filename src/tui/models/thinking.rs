//! 模型思考模式：能力推断与持久化状态清理。

use super::*;

/// loop 跟踪的模型能力：它的 reasoning 支持（以及 Ctrl+T 循环从哪个
/// 模式开始）、它能否看图、以及它的 context window 有多大。
/// 任意处为 `None` 表示"未知"——启动探测会发现真相，在此之前 loop
/// 保持乐观。
pub(super) type Thinking = (ReasoningSupport, Option<ThinkingMode>);

/// 为已验证的路由丢弃过时的持久化模式或 ladder。当先前获取的
///（更窄的）能力彼此一致时优先采用它们。
pub(super) fn verified_thinking(
    cfg: &ModelConfig,
    saved: Option<Option<Thinking>>,
) -> Option<Thinking> {
    let Some(model) = cfg.known_chat_model() else {
        // No hard-coded route: a static catalog row is the ladder authority
        // (providers.toml declares it and `apply_static_reasoning` overlays
        // it onto fetched rows). The persisted ladder may predate a widened
        // row (e.g. muse-ember persisted as ["low"] before the overlay was
        // wired), and intersecting with it would pin Ctrl+T to the stale
        // rung forever — the startup probe never re-runs once a ladder is
        // recorded. Re-seed from the static row instead, keeping only the
        // saved mode when the widened ladder still offers it.
        let statics = llm::models::static_entries(&cfg.provider_id, &cfg.static_models);
        if let Some(entry) = statics.iter().find(|e| e.id == cfg.model)
            && let Some(support) = entry.reasoning.clone()
        {
            let mode = saved
                .flatten()
                .and_then(|(_, mode)| mode)
                .filter(|&mode| support.supports(mode));
            return Some((support, mode));
        }
        return saved.flatten();
    };
    let known = model.reasoning();
    match saved {
        None => Some((known, None)),
        Some(None) => None,
        Some(Some((mut support, mode))) => {
            support
                .efforts
                .retain(|effort| known.efforts.contains(effort));
            if support.efforts.is_empty() {
                return None;
            }
            support.can_disable &= known.can_disable;
            let mode = mode.filter(|&mode| support.supports(mode));
            Some((support, mode))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_narrow_saved_ladder_is_reseeded_from_the_static_row() {
        // Regression: providers.toml widened muse-ember to five rungs, but the
        // persisted ["low"] ladder (recorded before the overlay was wired)
        // pinned Ctrl+T forever because the probe never re-runs.
        let mut cfg = ModelConfig::fallback();
        cfg.model = "meta/muse-ember-1.1".into();
        cfg.static_models = vec![llm::config::ProviderModel {
            id: "meta/muse-ember-1.1".into(),
            name: None,
            reasoning: vec![
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
                "max".into(),
            ],
            reasoning_off: Some(false),
            vision: Some(false),
            context: None,
            max_output: None,
            wire_api: None,
        }];
        use llm::ReasoningEffort::Low;
        let stale = ReasoningSupport {
            efforts: vec![Low],
            can_disable: true,
            default_effort: None,
        };
        let saved = Some(Some((stale, Some(ThinkingMode::Effort(Low)))));
        let (support, mode) = verified_thinking(&cfg, saved).expect("static row reseeds");
        assert_eq!(support.efforts.len(), 5);
        assert!(!support.can_disable);
        assert_eq!(mode, Some(ThinkingMode::Effort(Low)));
    }
}

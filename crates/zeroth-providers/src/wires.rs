//! 线格式注册表：一个 wire 的专属行为只在这里汇合一次。
//!
//! 每个 wire（Chat Completions、Responses、Anthropic Messages、Ollama 原生）
//! 在自己的模块里实现 [`Wire`]，注册表 [`of`] 是唯一的 `match WireApi`。
//! 新增一种 wire 只需要：新建模块、实现 trait、在 `of` 里加一行、在
//! [`WireApi`] 上加一个变体 —— 不会再散落到 auth、models、config 各处。

use std::sync::mpsc::Receiver;

use serde_json::Value;

use crate::Result;
use crate::auth::RequestAuth;
use crate::body::BodyReader;
use crate::config::{AuthScheme, ModelConfig, Provider, WireApi};
use crate::models::ModelEntry;
use crate::openai::{Delta, StreamOutcome};
use crate::wire::{ChatMessage, LlmError, ProviderReasoning};

/// 一种请求/响应格式的完整行为。
///
/// 默认实现覆盖多数 wire 的共通部分；只有真正属于该格式的差异才覆盖。
pub trait Wire: Sync {
    /// 请求路径，拼在算好的 base 之后。
    fn path(&self) -> &'static str;

    /// 流式响应的 `accept` 头。
    fn accept(&self) -> &'static str {
        "text/event-stream"
    }

    /// 把对话编码成流式请求体，返回读取端与精确字节数。
    ///
    /// # Errors
    ///
    /// 本地序列化失败时返回错误。
    fn body(
        &self,
        cfg: &ModelConfig,
        tools: &[Value],
        messages: Vec<ChatMessage>,
    ) -> Result<(BodyReader, u64)>;

    /// 取本轮 provider 签发的推理数据，供下一轮回放。
    fn replay(
        &self,
        _cfg: &ModelConfig,
        _outcome: &mut StreamOutcome,
    ) -> Option<ProviderReasoning> {
        None
    }

    /// 消费流式响应，逐段回调 `on_delta`。
    ///
    /// # Errors
    ///
    /// 取消、传输失败或帧解析失败时返回错误。
    fn drain(
        &self,
        rx: &Receiver<Result<Vec<u8>>>,
        cancel: &zeroth_model::cancel::CancelToken,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<StreamOutcome>;

    /// 该 wire 认的 API key 头；`None` 表示标准 `Authorization: Bearer`。
    fn key_header(&self) -> Option<&'static str> {
        None
    }

    /// 模型目录地址。
    fn models_url(&self, base: &str) -> String {
        format!("{}/models", base.trim_end_matches('/'))
    }

    /// 目录接口不可用时，是否回退到 Chat 兼容的 `/models`。
    fn chat_listing_fallback(&self) -> bool {
        false
    }

    /// 把目录响应解析成模型行。
    ///
    /// # Errors
    ///
    /// 响应不是可识别的目录时返回解码错误。
    fn parse_listing(
        &self,
        _client: &reqwest::blocking::Client,
        cfg: &ModelConfig,
        _auth: &RequestAuth,
        _base: &str,
        body: &str,
        _cancel: &zeroth_model::cancel::CancelToken,
    ) -> Result<Vec<ModelEntry>> {
        crate::models::parse_models_for_route(body, &cfg.provider_id, cfg.chat_route())
    }

    /// 从供应商配置算出聊天 base。
    fn chat_base(&self, provider: &Provider, override_base: Option<&str>) -> String {
        match override_base {
            Some(base) => crate::local::base_from_host(base, &provider.kwargs.api_base),
            None => provider.kwargs.api_base.clone(),
        }
    }

    /// base 是否必须是完整的 HTTP URL（Ollama 允许裸 `host:port`）。
    fn base_is_url(&self) -> bool {
        true
    }

    /// 给失败补上"下一步做什么"的提示。
    fn explain(&self, cfg: &ModelConfig, base: &str, error: LlmError) -> LlmError {
        generic_explain(cfg, base, error)
    }
}

/// 多数 wire 共用的失败提示：本机关闭、Cline / Command Code 拒绝、可选 key 的 `/login`。
pub(crate) fn generic_explain(cfg: &ModelConfig, base: &str, error: LlmError) -> LlmError {
    // 本机无 key 的服务连不上，通常只是没启动：给出有界重试提示。
    if cfg.auth.key_optional()
        && let LlmError::Unreachable { message, .. } = &error
        && let Some(advice) = crate::local::refused_advice(&cfg.provider_name, base, message)
    {
        return LlmError::Http(advice);
    }
    let LlmError::Api { status, body } = &error else {
        return error;
    };
    let advice = match cfg.auth {
        // 用户自己的 Cline key：套餐与额度拒绝。
        AuthScheme::ApiKey if crate::advice::is_cline_base(&cfg.api_base) => {
            crate::advice::cline_advice(*status, body)
        }
        // Command Code 的 Provider API：套餐、模型权限、额度、窗口与 ZDR。
        AuthScheme::ApiKey if crate::advice::is_commandcode_base(&cfg.api_base) => {
            crate::advice::commandcode_advice(*status, body)
        }
        // 用户自己跑的服务：上下文超限、后来才要求 token。
        AuthScheme::OptionalKey => {
            crate::local::refusal_advice(&cfg.provider_name, base, &cfg.model, *status, body)
        }
        AuthScheme::ApiKey => None,
    };
    match advice {
        Some(advice) => LlmError::Api {
            status: *status,
            body: advice,
        },
        None => error,
    }
}

/// 唯一的 `WireApi` 分派点。新增 wire 时这个 `match` 会强制你登记。
#[must_use]
pub fn of(api: WireApi) -> &'static dyn Wire {
    match api {
        WireApi::Chat => &crate::openai::ChatWire,
        WireApi::Responses => &crate::responses::ResponsesWire,
        WireApi::Anthropic => &crate::anthropic::AnthropicWire,
        WireApi::Ollama => &crate::ollama::OllamaWire,
    }
}

/// 配置里允许的 wire 名；未知名字由 serde 回退成 Chat，但要报给用户。
///
/// 拼写只写在 [`WireApi::as_str`] 一处，这里反向查表，不再另抄一份。
#[must_use]
pub fn from_name(name: &str) -> Option<WireApi> {
    WireApi::ALL
        .iter()
        .copied()
        .find(|api| api.as_str() == name)
}

impl WireApi {
    /// 全部变体，供反查与测试遍历。新增变体时本文件的几处穷尽 `match`
    /// 会先编译失败，逼你在这里补上一行。
    pub const ALL: &'static [Self] = &[Self::Chat, Self::Responses, Self::Anthropic, Self::Ollama];

    /// 配置里的拼写，与 `#[serde(rename_all = "snake_case")]` 同名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Responses => "responses",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
        }
    }

    /// 取这个 wire 的注册实现。
    #[must_use]
    pub fn wire(self) -> &'static dyn Wire {
        of(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wire_has_a_distinct_path() {
        let mut paths = std::collections::BTreeSet::new();
        for &api in WireApi::ALL {
            let path = api.wire().path();
            assert!(!path.is_empty(), "{api:?} 没有路径");
            assert!(paths.insert(path), "{api:?} 的路径与其他 wire 重复");
        }
    }

    #[test]
    fn config_spellings_resolve_to_the_same_wire() {
        for &api in WireApi::ALL {
            let name = api.as_str();
            assert_eq!(from_name(name), Some(api));
            assert_eq!(
                serde::Deserialize::deserialize(serde::de::value::StrDeserializer::<
                    serde::de::value::Error,
                >::new(name))
                .ok(),
                Some(api)
            );
        }
        assert_eq!(from_name("chat_completions"), None);
    }

    #[test]
    fn all_wires_are_registered_in_every_table() {
        // 两个穷尽 match 是编译期的看门人：新增变体却忘了登记时，
        // 这里先编译失败，而不是等到某个 wire 在运行时静默走错分支。
        for &api in WireApi::ALL {
            let _ = match api {
                WireApi::Chat | WireApi::Responses | WireApi::Anthropic | WireApi::Ollama => {
                    api.as_str()
                }
            };
            assert_eq!(from_name(api.as_str()), Some(api));
            let _ = api.wire().path();
        }
    }

    #[test]
    fn ollama_accepts_plain_hosts_and_reads_its_native_catalog() {
        assert!(!WireApi::Ollama.wire().base_is_url());
        assert_eq!(
            WireApi::Ollama.wire().models_url("http://127.0.0.1:11434/"),
            "http://127.0.0.1:11434/api/tags"
        );
        assert!(WireApi::Chat.wire().chat_listing_fallback());
        assert!(!WireApi::Anthropic.wire().chat_listing_fallback());
    }
}

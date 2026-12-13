//! OpenAI 兼容端点的流式客户端。
//!
//! 它面向所有接受 `/chat/completions` 形态的服务：OpenAI、OpenRouter、
//! Groq、Together、SambaNova、Ollama 的兼容层等等。端点与载荷构建、SSE 帧
//! 解析都是纯函数并有单测；[`OpenAiClient::stream_chat`] 是发出阻塞请求并
//! 消费响应的边界。各 wire 的差异由 [`crate::wires::Wire`] 实现持有，见
//! `docs/providers/llm.md`。

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;
use std::{borrow::Cow, io::Read};

use serde::Deserialize;
use serde_json::{Value, json};

use super::body::{BodyReader, BodySource, streamed_request};
use super::{ChatMessage, LlmError, Result};
use crate::config::ModelConfig;
use crate::thinking::ThinkingSplitter;
use zeroth_model::cancel::CancelToken;
use zeroth_model::events::{TokenUsage, ToolCallFragment};
use zeroth_model::tools::ToolCallRequest;

/// The per-operation deadline for the HTTP client (see
/// [`crate::util::http_client`]). It bounds the whole send/header exchange —
/// connect, upload, wait for headers — and every individual body read. It is
/// a **stall detector**, not a cancellation wake-up: draining polls the
/// [`CancelToken`] on its own `CANCEL_POLL_INTERVAL` schedule, so Esc is
/// honoured within that interval regardless of how long the network blocks.
pub const NET_OP_TIMEOUT: Duration = Duration::from_secs(120);

/// How often a drain loop checks for cancellation while waiting on bytes.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// One split delta shown to the caller for each SSE frame: visible response
/// text, hidden reasoning text (separated by [`ThinkingSplitter`]), and any
/// tool-call fragments streamed by this frame. Each fragment carries the slot
/// of the call it belongs to, so the caller can count tokens spent *producing*
/// a call just as it counts reasoning (`docs/ui/status-indicator.md`) and can
/// preview a `write` while its arguments arrive
/// (`docs/ui/write-streaming.md`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delta {
    pub tool_calls: Vec<ToolCallFragment>,
    pub reasoning: String,
    pub response: String,
}

/// What a finished stream produced: accumulated text/reasoning, the tool
/// calls the model asked for (empty for a plain answer), the provider's
/// `finish_reason`, and its token usage when the last frame carried a real
/// report (`stream_options.include_usage`; the backend forwards it as
/// [`zeroth_model::events::StreamEvent::Usage`]). The backend inspects
/// `tool_calls` to decide whether to run tools and loop again (see
/// `docs/tools/tools.md`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamOutcome {
    pub text: crate::thinking::ChatStreamResult,
    pub usage: Option<TokenUsage>,
    pub finish_reason: Option<String>,
    pub tool_calls: Vec<ToolCallRequest>,
    // OpenRouter's blocks are not visible text returned by the splitter.
    pub chat_reasoning_details: Option<crate::chat_reasoning::ReasoningDetails>,
    /// Anthropic thinking / redacted_thinking blocks, signatures included.
    pub anthropic_thinking: Option<Vec<crate::wire::AnthropicThinkingBlock>>,
    /// Responses API reasoning items, encrypted content included.
    pub responses_reasoning: Option<Vec<serde_json::Value>>,
    /// 带阶段标记的响应条目，按原顺序回放正文、调用和加密推理。
    pub responses_output: Option<Vec<serde_json::Value>>,
}

/// Why a stream ended, in the crate's own vocabulary. Every wire's spelling
/// of every cause collapses to one value, so the agent loop asks a single
/// question whatever the provider called it
/// (`docs/architecture/unfinished-replies.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// A content filter stopped the reply (`content_filter`).
    ContentFilter,
    /// The model ended its reply, or the provider gave no reason at all.
    Finished,
    /// The reply filled the model's whole context window (Anthropic's
    /// `model_context_window_exceeded`).
    ContextWindow,
    /// The provider stopped the model at the output-token cap before it was
    /// done: `length` on Chat Completions and Ollama, `max_tokens` on
    /// Anthropic, `max_output_tokens` on the Responses API.
    OutputCap,
}

impl StreamOutcome {
    /// Why this stream ended ([`StopReason`]), read case-insensitively from
    /// `finish_reason` — a shim may pass through its provider's own
    /// `MAX_TOKENS`. An unknown or missing reason counts as a normal finish.
    #[must_use]
    pub fn stop_reason(&self) -> StopReason {
        let Some(reason) = self.finish_reason.as_deref() else {
            return StopReason::Finished;
        };
        let lower = reason.to_ascii_lowercase();
        match lower.as_str() {
            "model_context_window_exceeded" => StopReason::ContextWindow,
            "content_filter" => StopReason::ContentFilter,
            "length" | "max_tokens" | "max_output_tokens" => StopReason::OutputCap,
            _ => StopReason::Finished,
        }
    }
}

/// A streaming chat client bound to one [`ModelConfig`], optionally carrying
/// the tool definitions offered to the model (the `tools` array).
#[derive(Debug, Clone)]
pub struct OpenAiClient {
    cfg: ModelConfig,
    /// The Chat Completions `tools` array. Empty means no tools, and
    /// `tool_choice` is omitted. Set through [`OpenAiClient::with_tools`].
    tools: Vec<serde_json::Value>,
    /// 每次真正发出的请求体字节数观察者 —— 边界层的 `ZEROTH_TIMING`
    /// 探针。库本身不写日志，只把 Content-Length 交出去
    /// （`docs/providers/request-size.md`）。
    observer: Option<RequestObserver>,
}

/// 一个请求发送前的字节数回调。由边界层注入，因此这个库不需要知道
/// 计时文件、环境变量或 TUI。
#[derive(Clone)]
pub struct RequestObserver(std::sync::Arc<dyn Fn(u64) + Send + Sync>);

impl RequestObserver {
    #[must_use]
    pub fn new(observer: impl Fn(u64) + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(observer))
    }

    fn note(&self, bytes: u64) {
        (self.0)(bytes);
    }
}

impl std::fmt::Debug for RequestObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RequestObserver(..)")
    }
}

impl OpenAiClient {
    #[must_use]
    pub fn new(cfg: ModelConfig) -> Self {
        let tools = Vec::new();
        Self {
            tools,
            cfg,
            observer: None,
        }
    }

    /// 每次请求体构造完成后回调它的精确字节数。重试的每一次尝试都会
    /// 回调一次——那是真实发生的上传。
    #[must_use]
    pub fn with_request_observer(mut self, observer: impl Fn(u64) + Send + Sync + 'static) -> Self {
        self.observer = Some(RequestObserver::new(observer));
        self
    }

    /// Take the reasoning data this round's provider issued, scoped to the
    /// route that issued it. Tool rounds use it to carry thinking blocks and
    /// reasoning items back; a continuation of a truncated or empty reply
    /// uses it too, so the model need not re-derive its reasoning from zero.
    pub fn provider_reasoning(
        &self,
        outcome: &mut StreamOutcome,
    ) -> Option<crate::wire::ProviderReasoning> {
        self.cfg.wire_api.wire().replay(&self.cfg, outcome)
    }

    /// 切换提供商时完整替换连接、凭证和协议，只保留工具集合与字节计量器。
    #[must_use]
    pub fn routed_to(&self, cfg: ModelConfig) -> Self {
        Self {
            cfg,
            tools: self.tools.clone(),
            observer: self.observer.clone(),
        }
    }

    /// Offer these tool definitions to the model (added to the payload as
    /// `tools` with `tool_choice: "auto"`). Empty means no tools are sent.
    #[must_use]
    pub fn with_tools(mut self, tools: Vec<serde_json::Value>) -> Self {
        self.tools = tools;
        self
    }

    /// Point this client at another **model** on the same provider — the
    /// `model:` of an agent definition (`docs/agents/subagents.md`).
    ///
    /// Thinking mode, vision and speed tier are dropped across the switch:
    /// all three were detected for the model being replaced, and sending a
    /// `reasoning` parameter to a model that does not reason — or
    /// `service_tier` to one that lists no tiers
    /// (`docs/providers/fast-mode.md`) — is exactly what makes a provider
    /// reject the whole request. Everything else — base, key, headers,
    /// provider kwargs, temperature, cache key — belongs to the provider and
    /// stays.
    #[must_use]
    pub fn with_model(mut self, model: &str) -> Self {
        self.cfg.model = model.to_string();
        self.cfg.service_tier = None;
        self.cfg.vision = None;
        self.cfg.thinking = None;
        self.cfg.thinks = false;
        self
    }

    /// The chat-completions endpoint (`{api_base}/chat/completions`),
    /// falling back to OpenAI when the base is empty.
    #[must_use]
    pub fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url(None))
    }

    /// The base each request is built on: an auth-seam override when one is
    /// supplied (a Copilot Business seat's own host), else the configured
    /// base, else OpenAI itself. Trailing slashes are trimmed.
    fn base_url(&self, override_base: Option<&str>) -> String {
        let chosen = override_base
            .filter(|base| !base.is_empty())
            .unwrap_or(&self.cfg.api_base);
        if chosen.is_empty() {
            "https://api.openai.com/v1".to_string()
        } else {
            chosen.trim_end_matches('/').to_string()
        }
    }

    /// 这次请求发往哪里：路径属于 wire 格式而不是供应商，同一个 base 下
    /// Responses 与 Chat Completions 是不同的端点（`docs/providers/chatgpt.md`）。
    fn request_url(&self, override_base: Option<&str>) -> String {
        format!("{}{}", self.base_url(override_base), self.wire().path())
    }

    /// 这个配置对应的 wire 实现。
    fn wire(&self) -> &'static dyn crate::wires::Wire {
        self.cfg.wire_api.wire()
    }

    /// The streaming request body as a JSON tree — `chat_request` serialized
    /// whole. This is the **tests'** view of the request; the wire uses
    /// [`request_stream`](Self::request_stream), which never builds the tree.
    #[must_use]
    pub fn build_payload(&self, messages: &[ChatMessage]) -> serde_json::Value {
        serde_json::to_value(chat_request(
            &self.cfg,
            &self.tools,
            Cow::Borrowed(messages),
        ))
        .unwrap_or(serde_json::Value::Null)
    }
}

/// 构造一个 Chat Completions 请求：模型、消息、`stream: true` 与标准的
/// `stream_options.include_usage`（请求最后的 usage 帧，让应用侧的 token
/// 记账与之一致）、可选温度、提示缓存字段
/// （`docs/providers/prompt-caching.md`：模型需要时加显式 `cache_control`
/// 断点，以及会话亲和 key 的 `prompt_cache_key` / OpenRouter 的
/// `session_id`）、合并进来的供应商 `extra_body`（例如
/// `venice_parameters`），以及会推理模型的当前思考模式
/// （`docs/providers/reasoning.md`）。
///
/// 除消息外所有字段都在一棵小树里；消息按**引用**传入并就地序列化。
/// 把整段对话物化成 `Value` 会在每一轮复制数 MB 的 base64 图片，
/// `docs/architecture/memory.md` 把它追到了进程增长上。只有显式缓存的
/// 模型才复制一份浅拷贝（图片共享），以便携带断点。
fn chat_request<'a>(
    cfg: &'a ModelConfig,
    tools: &'a [Value],
    messages: Cow<'a, [ChatMessage]>,
) -> ChatRequest<'a> {
    let mut fields = serde_json::Map::new();
    fields.insert("stream".to_string(), json!(true));
    // 两个内置供应商都认标准的 OpenAI 开关，并回一个带缓存明细的最终
    // usage 帧。不接受的 shim 可以用 `drop_params`（最后应用的
    // `drop_refused`）去掉它 —— kwarg 也能改，但 TOML 没有 null，所以
    // 不要在 TOML 里删除。
    fields.insert("stream_options".to_string(), json!({"include_usage": true}));

    // 显式缓存的模型（通过 OpenRouter 类聚合器访问的 anthropic/qwen id）
    // 只缓存被标记的块：给对话副本加临时断点。隐式缓存（OpenAI、Venice
    // 等）保持未改动的纯字符串形态 —— 无 key 的供应商也一样：用户自己跑
    // 的服务（LM Studio 的 `qwen/qwen3-8b`）沿用了聚合器的 id 写法，但
    // 断点不会产生提示缓存费用。
    let messages = if !cfg.auth.key_optional() && crate::cache::needs_cache_breakpoints(&cfg.model)
    {
        let mut marked = messages.into_owned();
        crate::cache::apply_cache_breakpoints(&mut marked);
        Cow::Owned(marked)
    } else {
        messages
    };

    if let Some(key) = cfg.cache_key.as_deref().filter(|key| !key.is_empty()) {
        // 每会话亲和 key：标准的 OpenAI `prompt_cache_key`（OpenRouter 和
        // Venice 都接受），再加 OpenRouter 自己的 `session_id`，让路由器
        // 把会话固定到同一个上游 —— 在一个供应商写的缓存另一个读不到。
        // Venice 会拒绝未知 key（"Unrecognized key(s)"），所以
        // `session_id` 只在 OpenRouter 下发。
        fields.insert("prompt_cache_key".to_string(), json!(key));
        let openrouter = cfg.api_base.to_ascii_lowercase().contains("openrouter");
        if openrouter {
            fields.insert("session_id".to_string(), json!(key));
        }
    }
    if let Some(temperature) = cfg.temperature {
        fields.insert("temperature".to_string(), json!(temperature));
    }
    // 选择的速度档位（`docs/providers/fast-mode.md`）—— OpenAI 自己的
    // `service_tier`，chat completions 与 Responses wire 接受方式一致。
    // 永远是模型记录里列出的档位，所以这里没有供应商会看到其 shim 拒绝的
    // 字段。
    if let Some(tier) = cfg.service_tier.as_deref() {
        fields.insert("service_tier".to_string(), json!(tier));
    }
    // 输出上限：模型声明的上限夹到保守默认值。在 `extra_body` 之前插入，
    // 供应商块自己的 `max_tokens` 仍然优先（`drop_params` 也能移除）。
    fields.insert(
        "max_tokens".to_string(),
        json!(cfg.output_cap(zeroth_model::limits::DEFAULT_MAX_OUTPUT_TOKENS)),
    );
    if !tools.is_empty() {
        fields.insert("tools".to_string(), json!(tools));
        fields.insert("tool_choice".to_string(), json!("auto"));
    }
    for (key, value) in &cfg.extra_body {
        fields.insert(key.clone(), value.clone());
    }
    // 思考字段在 `extra_body` **之后**应用，所以用户的 Ctrl+T 选择压过
    // 文件里的静态值（页脚绝不能声称一个过期的 `disable_thinking: true`
    // 会悄悄覆盖掉的档位）。
    if cfg.thinking.is_some() && cfg.known_chat_model().is_some() {
        // 显式选择拥有这些字段。过期的、不受支持的选择不能落回
        // `extra_body` 里的另一档。
        for field in ["thinking", "reasoning_effort", "reasoning"] {
            fields.remove(field);
        }
    }
    if let Some(mode) = cfg.effective_chat_thinking() {
        // 供应商服务端读的字段：默认是 OpenRouter 的 `reasoning` 对象，
        // 配置块声明时用 OpenAI 顶层的 `reasoning_effort` —— 绝不同时
        // 下发，因为对只读其中一个的服务端，另一个是未知字段
        // （`docs/providers/user-providers.md`）。
        match cfg.reasoning_param {
            crate::config::ReasoningParam::Reasoning => {
                if let Some(body) = super::reasoning::reasoning_body(mode) {
                    fields.insert("reasoning".to_string(), body);
                }
            }
            crate::config::ReasoningParam::ReasoningEffort => {
                if let Some(effort) = super::reasoning::reasoning_effort_value(mode) {
                    fields.insert("reasoning_effort".to_string(), json!(effort));
                }
            }
            crate::config::ReasoningParam::ReasoningEffortOff => {
                if let Some(effort) = super::reasoning::reasoning_effort_value_off(mode) {
                    fields.insert("reasoning_effort".to_string(), json!(effort));
                }
            }
            // 原生 DeepSeek：`thinking` 对象说明模型是否推理，显式的档位
            // 以 `reasoning_effort` 并列下发 —— 绝不用 OpenRouter 的
            // `reasoning` 对象，DeepSeek 不读它
            // （`docs/research/deepseek-adaptation.md`）。
            crate::config::ReasoningParam::DeepSeek => {
                let enabled = mode != super::reasoning::ThinkingMode::Off;
                fields.insert(
                    "thinking".to_string(),
                    json!({"type": if enabled { "enabled" } else { "disabled" }}),
                );
                if let Some(effort) = super::reasoning::effort_label(mode) {
                    fields.insert("reasoning_effort".to_string(), json!(effort));
                }
            }
        }
        // Venice 忽略 `reasoning.enabled` —— 它的开关是
        // `venice_parameters.disable_thinking`。带 `venice_parameters` 表
        // （Venice 家族标记）的供应商让它与模式同步；表内其他 key 保留。
        // 没有该表的供应商（OpenRouter）保持干净。
        if let Some(venice) = fields
            .get_mut("venice_parameters")
            .and_then(serde_json::Value::as_object_mut)
        {
            venice.insert(
                "disable_thinking".to_string(),
                json!(mode == super::reasoning::ThinkingMode::Off),
            );
        }
    }
    // 最后应用：服务端拒绝的字段在所有可能插入它的代码之后移除
    // （`docs/providers/user-providers.md`）。
    cfg.drop_refused(&mut fields);

    ChatRequest {
        model: Cow::Borrowed(&cfg.model),
        messages: Messages {
            list: messages,
            reasoning_content: cfg.needs_reasoning_content(),
            reasoning_route: crate::wire::ChatReasoningRoute::for_config(cfg),
        },
        fields,
    }
}

impl OpenAiClient {
    /// The streaming request as a body reader plus its exact byte length.
    ///
    /// # Errors
    ///
    /// Fails when the local serializer thread cannot be started or dies.
    pub fn request_stream(&self, messages: Vec<ChatMessage>) -> Result<(BodyReader, u64)> {
        self.request_body(messages)
    }

    fn request_body(&self, messages: Vec<ChatMessage>) -> Result<(BodyReader, u64)> {
        self.wire().body(&self.cfg, &self.tools, messages)
    }

    /// 给失败补上“下一步做什么”的提示，具体由当前 wire 决定。
    fn explain(&self, error: LlmError) -> LlmError {
        self.wire().explain(&self.cfg, &self.base_url(None), error)
    }

    /// Stream one completion, calling `on_delta` for each non-empty split
    /// delta. Polls `cancel` between SSE frames and stops as soon as it
    /// fires.
    ///
    /// Returns the final accumulated split result. Boundary code — real HTTP.
    ///
    /// # Errors
    ///
    /// Transport failures, non-2xx responses and a fired `cancel` all become
    /// [`LlmError`].
    pub fn stream_chat(
        &self,
        messages: Vec<ChatMessage>,
        cancel: &CancelToken,
        on_delta: impl FnMut(Delta),
    ) -> Result<StreamOutcome> {
        self.stream_chat_attempt(messages, cancel, on_delta, &mut false)
    }

    pub fn stream_chat_attempt(
        &self,
        messages: Vec<ChatMessage>,
        cancel: &CancelToken,
        mut on_delta: impl FnMut(Delta),
        sent: &mut bool,
    ) -> Result<StreamOutcome> {
        *sent = false;
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let client = crate::util::http_client(NET_OP_TIMEOUT)?;
        // How the request authenticates and where it goes: the stored key on
        // its scheme's header, and the configured base — resolution needs no IO.
        let auth = crate::auth::request_auth(&self.cfg)?;
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        *sent = true;
        let url = self.request_url(auth.base.as_deref());
        // Where to probe the host when sending fails
        // (`docs/providers/offline.md`): the same client, so the probe takes
        // the same path as the request did.
        let reach = Reachability::new(client.clone(), &url);
        // accept 头由 wire 决定：Ollama 流的是 NDJSON，不是 SSE。
        let mut request = client
            .post(url)
            .header("accept", self.wire().accept())
            .header("content-type", "application/json");
        if let Some(key) = &auth.bearer {
            request = request.bearer_auth(key);
        }
        for (name, value) in &self.cfg.extra_headers {
            request = request.header(name, value);
        }
        // The credential's own identity — the account a ChatGPT request
        // speaks for, and the client identity that account expects.
        for (name, value) in &auth.headers {
            request = request.header(name, value);
        }
        // The body streams from the serializer thread as the transport
        // uploads it — never held whole (`docs/architecture/memory.md`).
        let (body, length) = self.request_body(messages)?;
        // 精确的上传字节数，在发送前交给边界层的计时探针：缓存只省
        // prefill，不省上传，所以"等很久才有第一个字"要量这个数
        // （`docs/providers/request-size.md`）。
        if let Some(observer) = &self.observer {
            observer.note(length);
        }
        request = request.body(reqwest::blocking::Body::sized(body, length));

        // All blocking network IO — the send/header exchange and every body
        // read — runs on a detached transport thread feeding this channel, so
        // the drain below can poll `cancel` every CANCEL_POLL_INTERVAL no
        // matter how long the network blocks (a one-MB image upload, a
        // provider stuck on headers, a stream stalled midway). On cancel the
        // receiver is dropped; the transport exits at its next channel send,
        // or when its current operation trips NET_OP_TIMEOUT on a silent
        // socket. Detached and bounded, never joined (the loop's
        // detach-don't-join discipline, docs/input/interrupt.md).
        let (tx, rx) = std::sync::mpsc::sync_channel(RESPONSE_QUEUE_DEPTH);
        std::thread::spawn(move || run_transport(request, &tx, &reach));
        let outcome = self.wire().drain(&rx, cancel, &mut on_delta);
        outcome.map_err(|error| self.explain(error))
    }
}

/// A serialized Chat Completions request: the model, the conversation
/// **by reference** (or a marked copy for explicitly cached models — a
/// shallow copy whose images are shared), and every other field flattened
/// beside them. Built by [`OpenAiClient::chat_request`], written by
/// [`BodySource::write_to`].
#[derive(serde::Serialize)]
struct ChatRequest<'a> {
    model: Cow<'a, str>,
    messages: Messages<'a>,
    #[serde(flatten)]
    fields: serde_json::Map<String, serde_json::Value>,
}

/// The conversation part of the request. Assistant messages replay the
/// reasoning data issued by the matching route exactly as stored; when the
/// provider requires `reasoning_content` on every assistant turn, a missing
/// value is filled with an empty string; everything else serializes as-is.
struct Messages<'a> {
    list: Cow<'a, [ChatMessage]>,
    reasoning_content: bool,
    reasoning_route: Option<crate::wire::ChatReasoningRoute>,
}

impl serde::Serialize for Messages<'_> {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::{Error as _, SerializeSeq};
        let mut seq = serializer.serialize_seq(Some(self.list.len()))?;
        for message in self.list.iter() {
            let replayable = message.role == "assistant"
                && (self.reasoning_content
                    || message.provider_reasoning.as_ref().is_some_and(|memo| {
                        matches!(
                            &memo.route,
                            crate::wire::ReasoningRoute::Chat(route)
                                if self.reasoning_route.as_ref() == Some(route)
                        )
                    }));
            if !replayable {
                seq.serialize_element(message)?;
                continue;
            }
            let memo = message.provider_reasoning.as_ref().filter(|memo| {
                matches!(
                    &memo.route,
                    crate::wire::ReasoningRoute::Chat(route)
                        if self.reasoning_route.as_ref() == Some(route)
                )
            });
            let mut value = serde_json::to_value(message).map_err(S::Error::custom)?;
            if let Some(object) = value.as_object_mut() {
                match memo.map(|memo| &memo.replay) {
                    Some(crate::wire::ReasoningReplay::Details(details, _)) => {
                        object.insert("reasoning_details".to_string(), json!(details.as_ref()));
                    }
                    Some(crate::wire::ReasoningReplay::Text(text)) => {
                        object.insert("reasoning_content".to_string(), json!(text.as_ref()));
                    }
                    _ => {
                        object.insert("reasoning_content".to_string(), json!(""));
                    }
                }
            }
            seq.serialize_element(&value)?;
        }
        seq.end()
    }
}

impl ChatRequest<'_> {
    /// A request that borrows nothing — what the serializer thread receives.
    /// A shallow copy: images stay shared.
    fn into_owned(self) -> ChatRequest<'static> {
        ChatRequest {
            model: Cow::Owned(self.model.into_owned()),
            messages: Messages {
                list: Cow::Owned(self.messages.list.into_owned()),
                reasoning_content: self.messages.reasoning_content,
                reasoning_route: self.messages.reasoning_route,
            },
            fields: self.fields,
        }
    }
}

impl BodySource for ChatRequest<'static> {
    fn write_to(&self, out: &mut dyn std::io::Write) -> serde_json::Result<()> {
        super::body::write_json_streaming(out, self)
    }
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

/// Where to probe a host when a send fails (`docs/providers/offline.md`):
/// the request's own URL and the client it travelled through — same proxy,
/// trust roots and connection pool, so a successful probe proves the request
/// would have reached the host.
struct Reachability {
    client: reqwest::blocking::Client,
    url: Option<reqwest::Url>,
}

impl Reachability {
    fn new(client: reqwest::blocking::Client, url: &str) -> Self {
        Self {
            client,
            url: reqwest::Url::parse(url).ok(),
        }
    }

    /// Classify a send failure: [`LlmError::transport`] decides, and for a
    /// transport error the request does not blame on connect, the host
    /// itself is probed. Boundary code — the probe is real HTTP.
    fn classify(&self, error: &reqwest::Error) -> LlmError {
        let direct = LlmError::transport(error);
        if !matches!(direct, LlmError::Http(_)) {
            return direct;
        }
        let Some(url) = &self.url else {
            return direct;
        };
        let Ok(origin) = url.join("/") else {
            return direct;
        };
        match self.client.get(origin).send() {
            Err(probe) if probe.is_connect() => LlmError::Unreachable {
                host: crate::util::host_label(url),
                message: crate::util::transport_message(&probe),
            },
            _ => direct,
        }
    }
}

/// 四种协议共用一个有界接收窗口，最多排队十六块响应正文。
const RESPONSE_QUEUE_DEPTH: usize = 16;

/// 传输线程在队列满时等待；取消后接收端释放，立即解除发送阻塞。
fn run_transport(
    req: reqwest::blocking::RequestBuilder,
    tx: &SyncSender<Result<Vec<u8>>>,
    reach: &Reachability,
) {
    let mut response = match req.send() {
        Ok(response) => response,
        Err(error) => {
            // Classify here, while the typed error exists: a connection
            // that cannot be established waits for the network to return,
            // and everything else goes through bounded retries
            // (`docs/providers/offline.md`).
            let _ = tx.send(Err(reach.classify(&error)));
            return;
        }
    };
    if !response.status().is_success() {
        let status = response.status().as_u16();
        // 错误页也可能很大，不能绕过正常响应的分块限制。
        let mut bytes = Vec::new();
        let _ = response.take(65537).read_to_end(&mut bytes);
        let mut body = String::from_utf8_lossy(&bytes[..bytes.len().min(65536)]).into_owned();
        if bytes.len() > 65536 {
            body.push_str("… [truncated]");
        }
        let _ = tx.send(Err(LlmError::Api { status, body }));
        return;
    }
    forward_response(&mut response, tx);
}

fn forward_response(response: &mut impl Read, tx: &SyncSender<Result<Vec<u8>>>) {
    let mut chunk = [0u8; 8192];
    loop {
        let read = match response.read(&mut chunk) {
            // EOF: dropping `tx` tells the drain
            Ok(0) => return,
            Ok(read) => read,
            Err(error) => {
                // The connection existed, so this never waits — but the
                // cause (a reset, a stream closed early) is what the user
                // reads, not the client's bare `body error`.
                let _ = tx.send(Err(LlmError::body_read(&error)));
                return;
            }
        };
        // The drain is gone (cancelled): stop reading.
        if tx.send(Ok(chunk[..read].to_vec())).is_err() {
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// Draining a stream
// ---------------------------------------------------------------------------

/// 从一个字节通道里切行，交给 `on_line`；取消每
/// [`CANCEL_POLL_INTERVAL`] 轮询一次，所以即使传输卡在长网络操作里，
/// Esc/退出也能及时被确认。通道断开是干净的 EOF：先冲刷最后一个缓冲行，
/// 没有结尾换行的流仍能解析。四种 wire 共用这条循环，只是帧词汇不同。
pub(crate) fn pump_lines(
    rx: &Receiver<Result<Vec<u8>>>,
    cancel: &CancelToken,
    on_line: &mut impl FnMut(&[u8]) -> SseStep,
) -> Result<()> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        match rx.recv_timeout(CANCEL_POLL_INTERVAL) {
            Ok(Ok(chunk)) => {
                for &byte in &chunk {
                    if byte == b'\n' {
                        let step = on_line(&line);
                        line.clear();
                        match step {
                            SseStep::Continue => {}
                            SseStep::Done => return Ok(()),
                            SseStep::Fail(error) => return Err(error),
                        }
                    } else {
                        line.push(byte);
                    }
                }
            }
            Ok(Err(error)) => return Err(error),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                // 干净的 EOF。服务器最后一行没有结尾换行也要解析；光秃秃的
                // `[DONE]` 会变成空操作行。
                if !line.is_empty()
                    && let SseStep::Fail(error) = on_line(&line)
                {
                    return Err(error);
                }
                return Ok(());
            }
        }
    }
}

/// Drain a streamed Chat Completions response: reassemble SSE lines across
/// arbitrary chunk boundaries, dispatch each through [`process_sse_line`],
/// and poll `cancel` every [`CANCEL_POLL_INTERVAL`] whenever the channel is
/// quiet — so Esc/quit is acknowledged promptly even if the transport is
/// stuck in a long network operation. A disconnected channel is a clean EOF
/// (flush any final buffered line first, so a stream with no trailing
/// newline still parses). Pure with respect to the network — unit-tested by
/// feeding the channel directly.
///
/// A last-resort EOF: if the whole series of buffers turned out to be one
/// JSON completion — because the provider ignored `stream: true` or a shim
/// does not stream buffered replies — parse it once as a complete response
/// (content, reasoning and usage all together). Without this, a
/// `stream_options`-carrying request to a server that rejects or ignores
/// frames would yield nothing at all. The signature of "not SSE" is strict:
/// not one line in the series was SSE framing, not even a keep-alive comment —
/// a plain-JSON body never uses those forms (raw newlines cannot appear in a
/// JSON string), so a response carrying *any* stream evidence goes down the
/// SSE path. Ordinary SSE already parsed dully returns unchanged; only the
/// empty path is examined.
fn drain_stream(
    rx: &Receiver<Result<Vec<u8>>>,
    cancel: &CancelToken,
    on_delta: impl FnMut(Delta),
) -> Result<StreamOutcome> {
    // 总是组装 `reasoning_details`：不发这个字段的 provider 只多一次
    // contains 检查；Command Code 的 Muse 与 OpenRouter 的不透明块需要它
    // 跨工具轮存活。缓冲区受 `REPLAY_MAX_BYTES` 限制，遇到半帧就丢弃。
    drain_chat(rx, cancel, on_delta, true)
}

/// [`drain_stream`], with `capture_details` selecting whether OpenRouter's
/// structured reasoning blocks are also collected.
fn drain_chat(
    rx: &Receiver<Result<Vec<u8>>>,
    cancel: &CancelToken,
    mut on_delta: impl FnMut(Delta),
    capture_details: bool,
) -> Result<StreamOutcome> {
    let mut details = capture_details.then(crate::chat_reasoning::DetailBuffer::default);
    let mut splitter = ThinkingSplitter::new();
    let mut tools = ToolCallAccumulator::default();
    let mut finish_reason: Option<String> = None;
    let mut usage: Option<TokenUsage> = None;
    // A response that ignored `stream: true` has no SSE framing at all —
    // collect its raw lines (bounded) so EOF can fall back to parsing one
    // plain JSON completion rather than reporting a clean empty stream.
    let mut saw_sse_framing = false;
    let mut raw_body: Vec<u8> = Vec::new();
    pump_lines(rx, cancel, &mut |line: &[u8]| {
        if !saw_sse_framing {
            if is_sse_framing(line) {
                saw_sse_framing = true;
                raw_body.clear();
            } else if raw_body.len() + line.len() < RAW_BODY_MAX_BYTES {
                raw_body.extend_from_slice(line);
                raw_body.push(b'\n');
            } // past the cap the tail is dropped — the fallback then errors
        }
        if let Some(buffer) = details.as_mut()
            && let Ok(text) = std::str::from_utf8(line)
            && let Some(data) = sse_data(text)
        {
            buffer.feed(data);
        }
        process_sse_line(
            line,
            &mut splitter,
            &mut tools,
            &mut finish_reason,
            &mut usage,
            &mut on_delta,
        )
    })?;
    // No SSE framing at all: the provider answered with a plain body — a
    // shim ignoring `stream:true` and returning the whole JSON completion,
    // or a bare JSON error on a 200. Parse it as one payload; an
    // unparseable non-empty body is a decoding failure, never a clean empty
    // completion.
    if !saw_sse_framing {
        let body_text = String::from_utf8_lossy(&raw_body);
        let body = body_text.trim();
        if !body.is_empty() {
            if let Some(buffer) = details.as_mut() {
                buffer.feed(body);
            }
            let mut yielded = false;
            if let SseStep::Fail(error) = process_payload(
                body,
                &mut splitter,
                &mut tools,
                &mut finish_reason,
                &mut usage,
                &mut |delta| {
                    yielded = true;
                    on_delta(delta);
                },
            ) {
                return Err(error);
            }
            if !yielded && tools.is_empty() && finish_reason.is_none() {
                return Err(LlmError::Decode(
                    "the 200 response was not an SSE stream and did not parse as a chat completion"
                        .to_string(),
                ));
            }
        }
    }
    // Surface anything buffered mid-tag, so an EOF inside a partial
    // ` thinking`/`</think>` fragment does not swallow it.
    let (response_tail, reasoning_tail) = splitter.flush();
    if !response_tail.is_empty() || !reasoning_tail.is_empty() {
        on_delta(Delta {
            response: response_tail,
            reasoning: reasoning_tail,
            tool_calls: Vec::new(),
        });
    }
    Ok(StreamOutcome {
        text: splitter.finish(),
        tool_calls: tools.finish(),
        finish_reason,
        usage,
        chat_reasoning_details: details.and_then(crate::chat_reasoning::DetailBuffer::finish),
        ..StreamOutcome::default()
    })
}

// ---------------------------------------------------------------------------
// Tool-call accumulation
// ---------------------------------------------------------------------------

/// Folds streamed `tool_calls` fragments into complete calls. Streamed
/// arguments arrive as raw JSON string pieces that must be concatenated
/// before parsing; the shape varies by provider, which makes this a brittle
/// spot worth separating and unit-testing. See `docs/tools/tools.md`.
#[derive(Debug, Default)]
pub struct ToolCallAccumulator {
    calls: Vec<PartialToolCall>,
}

#[derive(Debug, Default)]
struct PartialToolCall {
    /// The wire `index`, when the provider sends one (some reuse it for
    /// parallel calls; the non-streaming `message.tool_calls` array omits it).
    index: Option<usize>,
    id: String,
    name: String,
    arguments: String,
}

impl ToolCallAccumulator {
    /// Fold one streamed tool-call fragment. `id`/`name` override when
    /// non-empty (they arrive once); `arguments` pieces concatenate. A
    /// fragment carrying a *different*, non-empty `id` from the entry it
    /// would continue is a new parallel call, never a merge — providers such
    /// as Gemini's OpenAI layer reuse index 0 for each parallel call, and the
    /// non-streaming `message.tool_calls` shape omits `index` entirely, so
    /// keying on index alone would corrupt distinct calls into one.
    ///
    /// Returns the **slot** the fragment folded into — its entry's position,
    /// stable within the round — which is the identity its streamed piece
    /// carries ([`ToolCallFragment::index`],
    /// `docs/ui/write-streaming.md`). The wire `index` alone cannot serve:
    /// it repeats across the calls above.
    fn push(
        &mut self,
        index: Option<usize>,
        id: Option<&str>,
        name: Option<&str>,
        arguments: Option<&str>,
    ) -> usize {
        // Which entry would this fragment continue? With an index, the latest
        // entry carrying it (so later content follows the same split); with
        // none, simply the latest entry.
        let candidate = match index {
            Some(wire_index) => self
                .calls
                .iter()
                .rposition(|call| call.index == Some(wire_index)),
            None => self.calls.len().checked_sub(1),
        };
        let candidate = candidate.filter(|&position| match id {
            Some(id) if !id.is_empty() => {
                self.calls[position].id.is_empty() || self.calls[position].id == id
            }
            _ => true,
        });
        let slot = match candidate {
            Some(position) => position,
            None => {
                self.calls.push(PartialToolCall {
                    index,
                    ..PartialToolCall::default()
                });
                self.calls.len() - 1
            }
        };
        {
            let entry = &mut self.calls[slot];
            if let Some(fresh) = id.filter(|id| !id.is_empty()) {
                entry.id = fresh.to_string();
            }
            if let Some(fresh) = name.filter(|name| !name.is_empty()) {
                entry.name = fresh.to_string();
            }
            if let Some(fragment) = arguments {
                entry.arguments.push_str(fragment);
            }
        }
        slot
    }

    /// Has any tool-call delta been seen?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    /// The finished calls in stream order (deltas with no name are dropped —
    /// an incomplete fragment); a call with no id gets a synthesized
    /// `call_{index}` (its position when the wire sent no index), so result
    /// messages can still pair with it.
    #[must_use]
    pub fn finish(self) -> Vec<ToolCallRequest> {
        let mut finished = Vec::with_capacity(self.calls.len());
        for (position, call) in self.calls.into_iter().enumerate() {
            if call.name.is_empty() {
                continue;
            }
            let id = if call.id.is_empty() {
                format!("call_{}", call.index.unwrap_or(position))
            } else {
                call.id
            };
            finished.push(ToolCallRequest {
                id,
                name: call.name,
                arguments: call.arguments,
            });
        }
        finished
    }
}

/// What one processed SSE line means to the drain loop.
pub(crate) enum SseStep {
    /// Keep reading (a delta was emitted, or the line was skippable).
    Continue,
    /// The `data: [DONE]` sentinel — the stream is complete.
    Done,
    /// The provider reported a failure in-band with an `{"error": …}` frame
    /// (aggregators send these on an HTTP 200 stream and then close without
    /// `[DONE]`) — the stream failed, and the round must surface it.
    Fail(LlmError),
}

/// Parse and dispatch one SSE line's bytes: skip non-`data:` lines and empty
/// deltas, feed text/reasoning to `splitter` (emitting through `on_delta`),
/// fold any `tool_calls` fragments into `tools`, and record
/// `finish_reason`. Invalid UTF-8 is skipped, never fatal.
fn process_sse_line(
    line: &[u8],
    splitter: &mut ThinkingSplitter,
    tools: &mut ToolCallAccumulator,
    finish_reason: &mut Option<String>,
    usage: &mut Option<TokenUsage>,
    on_delta: &mut impl FnMut(Delta),
) -> SseStep {
    match std::str::from_utf8(line).ok().and_then(sse_data) {
        Some("[DONE]") => SseStep::Done,
        Some(data) => process_payload(data, splitter, tools, finish_reason, usage, on_delta),
        None => SseStep::Continue,
    }
}

/// Parse and dispatch one JSON payload through the same machinery (the body
/// of a `data:` frame — or, at EOF, a whole non-SSE response body): surface
/// in-band errors, feed text/reasoning to `splitter`, fold `tool_calls`
/// fragments into `tools`, and record `finish_reason`.
fn process_payload(
    data: &str,
    splitter: &mut ThinkingSplitter,
    tools: &mut ToolCallAccumulator,
    finish_reason: &mut Option<String>,
    usage: &mut Option<TokenUsage>,
    on_delta: &mut impl FnMut(Delta),
) -> SseStep {
    if let Some(error) = failure_in_frame(data) {
        return SseStep::Fail(error);
    }
    // The round's usage rides on one (usually final) frame — capture the last
    // non-empty report; before it, delta frames carry `"usage": null`.
    if let Some(report) = counts_in_frame(data) {
        *usage = Some(report);
    }
    // Tool-call fragments and the finish reason ride the same JSON frame as
    // text deltas — fold them before the content early-return, so a
    // tool-only frame (no content) is never skipped. Each name/argument
    // fragment is also surfaced under the slot it folded into, so the caller
    // can count tokens spent *producing* the call
    // (docs/ui/status-indicator.md) and preview it
    // (docs/ui/write-streaming.md).
    let (fragments, reason) = calls_in_frame(data);
    if reason.is_some() {
        *finish_reason = reason;
    }
    let mut pieces: Vec<ToolCallFragment> = Vec::new();
    for fragment in fragments {
        let slot = tools.push(
            fragment.index,
            fragment.id.as_deref(),
            fragment.name.as_deref(),
            fragment.arguments.as_deref(),
        );
        let ToolCallDeltaParsed {
            name, arguments, ..
        } = fragment;
        let piece = ToolCallFragment {
            index: slot,
            name: name.unwrap_or_default(),
            arguments: arguments.unwrap_or_default(),
        };
        if piece.name.is_empty() && piece.arguments.is_empty() {
            continue;
        }
        pieces.push(piece);
    }
    let (content, reasoning) = parse_sse_data(data);
    // Nothing presentable in this frame (a keep-alive, or a finish_reason-only
    // frame).
    if content.is_empty() && reasoning.is_empty() && pieces.is_empty() {
        return SseStep::Continue;
    }
    let (response_delta, reasoning_delta) = splitter.feed(&content, &reasoning);
    if !response_delta.is_empty() || !reasoning_delta.is_empty() || !pieces.is_empty() {
        on_delta(Delta {
            response: response_delta,
            reasoning: reasoning_delta,
            tool_calls: pieces,
        });
    }
    SseStep::Continue
}

/// An SSE-frame failure with no HTTP status of its own.
pub(crate) fn in_band_failure(message: String) -> SseStep {
    SseStep::Fail(LlmError::Api {
        status: 0,
        body: message,
    })
}

/// The wire shape of an in-band error frame: `{"error": {"message", "code"?}}`.
/// A code is usually numeric to resemble an HTTP status (OpenRouter), but
/// some providers send a string label — both map to [`LlmError::Api`] (a
/// string code becomes status 0, keeping the message). The error stays a
/// borrowed slice, so a frame not naming one — every ordinary delta,
/// including `"error": null` — costs only its usual scan, while a
/// string-valued error (`{"error": "Model unloaded."}`) is read as its
/// message.
#[derive(Debug, Deserialize)]
struct ErrorPayload<'a> {
    #[serde(borrow, rename = "error")]
    alert: &'a serde_json::value::RawValue,
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    #[serde(default, rename = "message")]
    text: Option<String>,
    #[serde(default, rename = "code")]
    status: Option<serde_json::Value>,
}

/// Detect an in-band failure in one SSE `data:` payload: an `{"error": …}`
/// frame, or a frame that is **only a JSON string** — how LM Studio reports
/// that the prompt outgrew the context its model was loaded with, before it
/// closes the stream (`docs/providers/local-models.md`); skipped, that would
/// end the round with neither reply nor error. An ordinary delta frame
/// returns `None` (including unparsable ones — they are still skipped, and a
/// keep-alive should not kill the stream).
fn failure_in_frame(data: &str) -> Option<LlmError> {
    fn api_error(body: String) -> Option<LlmError> {
        if body.trim().is_empty() {
            return None;
        }
        Some(LlmError::Api { status: 0, body })
    }
    if data.trim_start().starts_with('"') {
        return api_error(serde_json::from_str(data).ok()?);
    }
    let payload: ErrorPayload = serde_json::from_str(data).ok()?;
    let raw = payload.alert.get();
    if raw.trim_start().starts_with('"') {
        return api_error(serde_json::from_str(raw).ok()?);
    }
    let error: ErrorBody = serde_json::from_str(raw).ok()?;
    let status = match error.status.as_ref().and_then(serde_json::Value::as_u64) {
        Some(code) => u16::try_from(code).unwrap_or(0),
        None => 0,
    };
    let body = match error.text.filter(|text| !text.trim().is_empty()) {
        Some(text) => text,
        None => data.to_string(),
    };
    Some(LlmError::Api { status, body })
}

/// The cap on raw body bytes kept by [`drain_stream`] for the EOF
/// JSON-completion fallback — an ordinary completion fits comfortably; past
/// it the fallback gives up and reports a decoding error rather than growing.
const RAW_BODY_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Is this line SSE framing (any field line or comment line)? A plain JSON
/// body line never is: a raw newline cannot appear inside a JSON string, so
/// body lines begin with `{`, whitespace or a quoted key — never
/// `data:`/`:`.
fn is_sse_framing(line: &[u8]) -> bool {
    const FIELD_PREFIXES: [&[u8]; 5] = [b"data:", b"event:", b"id:", b"retry:", b":"];
    FIELD_PREFIXES.iter().any(|prefix| line.starts_with(prefix))
}

/// Extract the `data:` payload of an SSE line, or `None` for a comment, an
/// empty line, or another field. One optional space after the colon is
/// stripped.
pub(crate) fn sse_data(line: &str) -> Option<&str> {
    let payload = line.strip_prefix("data:")?;
    let payload = match payload.strip_prefix(' ') {
        Some(trimmed) => trimmed,
        None => payload,
    };
    Some(payload.trim_end_matches(['\r', '\n']))
}

/// The wire shape of one streamed chunk. `choices[].delta` carries
/// incremental text; a non-streaming server may put it under `message`
/// instead.
#[derive(Debug, Deserialize)]
struct StreamPayload {
    #[serde(default, rename = "choices")]
    frames: Vec<StreamChoice>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    #[serde(default, rename = "finish_reason")]
    stop: Option<String>,
    #[serde(default, rename = "message")]
    whole: Option<StreamDelta>,
    #[serde(default, rename = "delta")]
    step: Option<StreamDelta>,
}

#[derive(Debug, Default, Deserialize)]
struct StreamDelta {
    #[serde(default, rename = "tool_calls")]
    calls: Option<Vec<ToolCallDelta>>,
    #[serde(default, rename = "reasoning")]
    thought: Option<String>,
    #[serde(default, rename = "reasoning_content")]
    thought_alt: Option<String>,
    #[serde(default, rename = "content")]
    visible: Option<String>,
}

/// One streamed `tool_calls[]` entry — the fragmented Chat Completions
/// shape. `index` stays `None` when absent (the non-streaming
/// `message.tool_calls` array has none), so the accumulator can tell "no
/// index" from "index 0".
#[derive(Debug, Deserialize)]
struct ToolCallDelta {
    #[serde(default, rename = "function")]
    body: Option<FunctionDelta>,
    #[serde(default, rename = "id")]
    call_id: Option<String>,
    #[serde(default, rename = "index")]
    slot: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
struct FunctionDelta {
    #[serde(default, rename = "arguments")]
    args: Option<String>,
    #[serde(default, rename = "name")]
    label: Option<String>,
}

/// One parsed tool-call fragment, flattened for the accumulator.
struct ToolCallDeltaParsed {
    arguments: Option<String>,
    name: Option<String>,
    id: Option<String>,
    index: Option<usize>,
}

/// Extract `tool_calls` fragments and the `finish_reason` from one SSE
/// `data:` frame (a second parse of the same JSON; [`parse_sse_data`] focuses
/// on content/reasoning). An unparsable frame yields nothing.
fn calls_in_frame(data: &str) -> (Vec<ToolCallDeltaParsed>, Option<String>) {
    let Ok(payload) = serde_json::from_str::<StreamPayload>(data) else {
        return (Vec::new(), None);
    };
    let mut calls = Vec::new();
    let mut finish = None;
    for choice in payload.frames {
        if let Some(reason) = choice.stop.filter(|reason| !reason.is_empty()) {
            finish = Some(reason);
        }
        let delta = choice.step.or(choice.whole).unwrap_or_default();
        for call in delta.calls.into_iter().flatten() {
            let (name, arguments) = match call.body {
                Some(function) => (function.label, function.args),
                None => (None, None),
            };
            calls.push(ToolCallDeltaParsed {
                index: call.slot,
                id: call.call_id,
                name,
                arguments,
            });
        }
    }
    (calls, finish)
}

/// The `usage` block of a streamed frame (or a whole non-SSE completion) —
/// OpenAI's billing shape, with prompt-cache details nested under
/// `prompt_tokens_details`, plus the top-level `cache_read_input_tokens` /
/// `cache_creation_input_tokens` aliases that Venice- and Anthropic-style
/// shims send. Every field defaults, so a partial report still parses.
#[derive(Debug, Default, Deserialize)]
struct UsagePayload {
    #[serde(default, rename = "cache_creation_input_tokens")]
    cache_write: Option<u64>,
    #[serde(default, rename = "cache_read_input_tokens")]
    cache_read: Option<u64>,
    #[serde(default, rename = "completion_tokens_details")]
    output_detail: Option<CompletionTokensDetails>,
    #[serde(default, rename = "prompt_tokens_details")]
    input_detail: Option<PromptTokensDetails>,
    #[serde(default, rename = "completion_tokens")]
    output: Option<u64>,
    #[serde(default, rename = "prompt_tokens")]
    input: Option<u64>,
    /// DeepSeek's spelling of a cache **read** (`prompt_cache_hit_tokens`),
    /// top-level beside `prompt_tokens`; its `prompt_cache_miss_tokens` is
    /// the complement, so there is no write count
    /// (`docs/providers/deepseek.md`).
    #[serde(default, rename = "prompt_cache_hit_tokens")]
    hits: Option<u64>,
    /// Kimi's top-level spelling of the same number (`cached_tokens`).
    #[serde(default, rename = "cached_tokens")]
    plain_cached: Option<u64>,
}

/// The `completion_tokens_details` block: a breakdown of what the round
/// *generated*. Only the reasoning part matters here — it is what the
/// `Thought for …` cell reports (`docs/ui/thinking-stream.md`).
#[derive(Debug, Default, Deserialize)]
struct CompletionTokensDetails {
    #[serde(default, rename = "reasoning_tokens")]
    thoughts: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct PromptTokensDetails {
    /// The Anthropic-style spelling some shims nest here instead.
    #[serde(default, rename = "cache_creation_input_tokens")]
    written_alt: Option<u64>,
    /// OpenRouter's cache-write spelling.
    #[serde(default, rename = "cache_write_tokens")]
    written: Option<u64>,
    #[serde(default, rename = "cached_tokens")]
    read: Option<u64>,
}

/// Extract one frame's usage report as [`TokenUsage`], or `None` when the
/// frame carries no usage (`"usage": null` on delta frames) or an all-zero
/// block (meaningless — never a real round). A third targeted parse of the
/// same JSON, like [`parse_sse_tool_calls`].
fn counts_in_frame(data: &str) -> Option<TokenUsage> {
    #[derive(Deserialize)]
    struct UsageEnvelope {
        #[serde(default, rename = "usage")]
        report: Option<UsagePayload>,
    }
    let envelope: UsageEnvelope = serde_json::from_str(data).ok()?;
    let counts = envelope.report?;
    let input = counts.input.unwrap_or(0);
    let output = counts.output.unwrap_or(0);
    if input == 0 && output == 0 {
        return None;
    }
    let details = counts.input_detail.as_ref();
    // 零表示「这个字段没有数据」，不是对命中数的否定：几家 DeepSeek 兼容网关
    // 会附上空的 `prompt_tokens_details.cached_tokens: 0`，同时把真实命中数报在
    // 顶层的 `prompt_cache_hit_tokens`。若先取嵌套的 0，就会把一次缓存命中算成
    // 全新输入——正是「缓存命中很差」的症状。优先取正的嵌套读数（OpenAI/
    // OpenRouter），为 0 时再退到顶层的几种写法（DeepSeek、Kimi、Venice/Anthropic shim）。
    let nested = details.and_then(|details| details.read).filter(|n| *n > 0);
    let cached = nested
        .or(counts.hits)
        .or(counts.plain_cached)
        .or(counts.cache_read)
        .unwrap_or(0);
    let cache_write = details
        .and_then(|details| details.written)
        .or_else(|| details.and_then(|details| details.written_alt))
        .or(counts.cache_write)
        .unwrap_or(0);
    let reasoning = counts
        .output_detail
        .as_ref()
        .and_then(|details| details.thoughts)
        .unwrap_or(0);
    Some(TokenUsage {
        reasoning,
        cache_write,
        cached,
        output,
        input,
    })
}

/// Parse an SSE `data:` JSON payload into `(content, reasoning)`,
/// concatenating across choices (chat completions almost always has exactly
/// one). An unparsable payload yields empty deltas (skipped by the caller),
/// never an error — a provider's keep-alive or non-delta frame must not kill
/// the stream.
fn parse_sse_data(data: &str) -> (String, String) {
    let Ok(payload) = serde_json::from_str::<StreamPayload>(data) else {
        return (String::new(), String::new());
    };
    let mut content = String::new();
    let mut reasoning = String::new();
    for choice in payload.frames {
        let delta = choice.step.or(choice.whole).unwrap_or_default();
        if let Some(chunk) = delta.visible {
            content.push_str(&chunk);
        }
        if let Some(chunk) = delta.thought_alt.or(delta.thought) {
            reasoning.push_str(&chunk);
        }
    }
    (content, reasoning)
}

pub(crate) struct ChatWire;

impl crate::wires::Wire for ChatWire {
    fn path(&self) -> &'static str {
        "/chat/completions"
    }

    fn body(
        &self,
        cfg: &ModelConfig,
        tools: &[Value],
        messages: Vec<ChatMessage>,
    ) -> Result<(BodyReader, u64)> {
        streamed_request(chat_request(cfg, tools, Cow::Owned(messages)).into_owned())
    }

    fn replay(
        &self,
        cfg: &ModelConfig,
        outcome: &mut StreamOutcome,
    ) -> Option<crate::wire::ProviderReasoning> {
        use crate::wire::{ProviderReasoning, ReasoningReplay, ReasoningRoute};
        let route = crate::wire::ChatReasoningRoute::for_config(cfg)?;
        let replay = if let Some(details) = outcome.chat_reasoning_details.take() {
            ReasoningReplay::Details(details.blocks.into(), details.bytes)
        } else {
            let text = &outcome.text.reasoning;
            if text.is_empty() || text.len() > crate::chat_reasoning::REPLAY_MAX_BYTES {
                return None;
            }
            ReasoningReplay::Text(std::sync::Arc::from(text.as_str()))
        };
        Some(ProviderReasoning {
            route: ReasoningRoute::Chat(route),
            replay,
        })
    }

    fn drain(
        &self,
        rx: &std::sync::mpsc::Receiver<Result<Vec<u8>>>,
        cancel: &CancelToken,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<StreamOutcome> {
        drain_stream(rx, cancel, on_delta)
    }

    fn chat_listing_fallback(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod body_tests;

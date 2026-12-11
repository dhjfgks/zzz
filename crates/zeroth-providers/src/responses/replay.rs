//! 保留有阶段标记的响应条目及其顺序，回放时不把过渡语误写成最终答复。

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// 只留文字、调用和加密推理，不复制响应里的工具声明或其它大字段。
#[derive(Default)]
pub(super) struct OutputReplay {
    items: BTreeMap<usize, Kept>,
    ids: BTreeMap<String, usize>,
    next: usize,
    current_message: Option<usize>,
}

enum Kept {
    Message { phase: Option<String>, text: String },
    Call(Value),
    Reasoning(Value),
}

impl OutputReplay {
    pub(super) fn observe(&mut self, frame: &Value) {
        match frame.get("type").and_then(Value::as_str) {
            Some("response.output_item.added" | "response.output_item.done") => {
                let Some(item) = frame.get("item") else {
                    return;
                };
                let kind = item.get("type").and_then(Value::as_str);
                if !matches!(kind, Some("message" | "function_call" | "reasoning")) {
                    return;
                }
                let at = self.index(frame, item.get("id").and_then(Value::as_str));
                self.current_message = if kind == Some("message")
                    && frame.get("type").and_then(Value::as_str)
                        == Some("response.output_item.added")
                {
                    Some(at)
                } else {
                    None
                };
                self.keep(at, item);
            }
            Some("response.output_text.delta") => {
                let at = frame
                    .get("output_index")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .or_else(|| {
                        frame
                            .get("item_id")
                            .and_then(Value::as_str)
                            .and_then(|id| self.ids.get(id).copied())
                    })
                    .or(self.current_message);
                let Some(at) = at else { return };
                if let Some(Kept::Message { text, .. }) = self.items.get_mut(&at)
                    && let Some(delta) = frame.get("delta").and_then(Value::as_str)
                {
                    text.push_str(delta);
                }
            }
            Some("response.completed" | "response.incomplete") => {
                // 有的网关只在末帧给完整条目；索引是 output 中的位置。
                if let Some(output) = frame
                    .get("response")
                    .and_then(|r| r.get("output"))
                    .and_then(Value::as_array)
                {
                    for (position, item) in output.iter().enumerate() {
                        let at = item
                            .get("id")
                            .and_then(Value::as_str)
                            .and_then(|id| self.ids.get(id).copied())
                            .unwrap_or(position);
                        self.keep(at, item);
                    }
                }
            }
            _ => {}
        }
    }

    fn index(&mut self, frame: &Value, id: Option<&str>) -> usize {
        let at = frame
            .get("output_index")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .or_else(|| id.and_then(|id| self.ids.get(id).copied()))
            .unwrap_or(self.next);
        self.next = self.next.max(at.saturating_add(1));
        if let Some(id) = id {
            self.ids.insert(id.to_owned(), at);
        }
        at
    }

    fn keep(&mut self, at: usize, item: &Value) {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => {
                let phase = item
                    .get("phase")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let entry = self.items.entry(at).or_insert_with(|| Kept::Message {
                    phase: None,
                    text: String::new(),
                });
                if let Kept::Message { phase: saved, text } = entry {
                    if let Some(phase) = phase {
                        *saved = Some(phase.to_owned());
                    }
                    let complete: String = item
                        .get("content")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|part| {
                            part.get("type").and_then(Value::as_str) == Some("output_text")
                        })
                        .filter_map(|part| part.get("text").and_then(Value::as_str))
                        .collect();
                    if !complete.is_empty() {
                        *text = complete;
                    }
                }
            }
            Some("function_call") => {
                if let (Some(id), Some(name), Some(arguments)) = (
                    item.get("call_id").and_then(Value::as_str),
                    item.get("name").and_then(Value::as_str),
                    item.get("arguments").and_then(Value::as_str),
                ) {
                    self.items.insert(at, Kept::Call(json!({"type":"function_call","call_id":id,"name":name,"arguments":arguments})));
                }
            }
            Some("reasoning")
                if item
                    .get("encrypted_content")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty()) =>
            {
                self.items.insert(at, Kept::Reasoning(item.clone()));
            }
            _ => {}
        }
    }

    pub(super) fn finish(self) -> Option<Vec<Value>> {
        // 没有带正文的阶段标记时沿用原有编码路径，让其它供应商的请求字节
        // 保持不变；空正文的 phase 没有可回放的内容。
        if !self.items.values().any(|item| {
            matches!(
                item,
                Kept::Message {
                    phase: Some(_),
                    text
                } if !text.is_empty()
            )
        }) {
            return None;
        }
        let mut called = false;
        Some(self.items.into_values().filter_map(|item| match item {
            Kept::Call(value) => { called = true; Some(value) }
            Kept::Reasoning(value) => Some(value),
            Kept::Message { phase, text } => {
                if text.is_empty() { return None; }
                let mut value = json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]});
                // 调用结果在整条响应之后才追加；这段间隙里的 commentary 标记会被拒绝。
                if let Some(phase) = phase.filter(|p| !(called && p == "commentary")) {
                    value["phase"] = json!(phase);
                }
                Some(value)
            }
        }).collect())
    }
}

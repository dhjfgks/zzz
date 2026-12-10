//! `/search <text>`：在**过去会话的正文**里找查询词，然后把命中的会话交给
//! `/resume` 选择器。
//!
//! 为什么不用现成的索引：`{root}/index.v1.json` 里的 `snippet` 只取每个
//! rollout 的**头部**（`RESUME_HEAD_LINES` 行）再留前 2 + 后 2 条，全库加起来
//! 覆盖不到正文的百分之几，且它按需整体重写——往里塞全文会让每次 `/resume`
//! 都重写一个大文件。所以这里按需扫一遍 rollout，只挑 `message` 记录。
//!
//! 为什么默认不搜 `tool` 和 `reasoning`：rollout 里 `tool` 记录是体积的大头
//! （实测约三分之二），`reasoning` 是模型的草稿；两者作为"过去聊过什么"的
//! 召回价值低，噪声高，隐私也重。要那些内容用 `read` 更准。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use zeroth_kernel::session::ContentHit;

/// 片段在列表行里的长度上限（字符）。再长也只是背景，选择器一行放不下。
pub(crate) const SEARCH_SNIPPET_CHARS: usize = 120;

/// 扫描上限：与 `/resume` 的目录遍历上限一致，避免病态目录把命令挂住。
pub(crate) const SEARCH_FILE_CAP: usize = super::resume::RESUME_WALK_CAP;

/// 在 `root` 下的 rollout 里找 `query`，返回 `路径 → 命中`。
///
/// 匹配是大小写不敏感的**子串**匹配（不是词边界），因为中文没有词边界，
/// 而混用的代码标识符本来就该按子串找。空查询返回空表。
///
/// I/O 失败逐个文件忽略：一个坏的 rollout 不该让整次搜索失败。
pub(crate) fn search_contents(root: &Path, query: &str) -> BTreeMap<PathBuf, ContentHit> {
    let needle = query.trim().to_lowercase();
    let mut hits = BTreeMap::new();
    if needle.is_empty() {
        return hits;
    }
    for path in super::resume::rollout_candidates_capped(root, SEARCH_FILE_CAP) {
        if let Some(hit) = search_one(&path, &needle) {
            hits.insert(path, hit);
        }
    }
    hits
}

/// 单个 rollout 的命中数，以及首条命中的片段。
fn search_one(path: &Path, needle: &str) -> Option<ContentHit> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut count = 0usize;
    let mut snippet = String::new();
    for line in text.lines() {
        // 字节级预筛：rollout 里绝大多数行是 tool/reasoning，先按类型剔掉，
        // 免去为每个大对象做一次 JSON 解析。
        if !line.contains(r#""type":"message""#) && !line.contains(r#""type": "message""#) {
            continue;
        }
        let Ok(record) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(body) = record
            .get("payload")
            .and_then(|p| p.get("text"))
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        if !body.to_lowercase().contains(needle) {
            continue;
        }
        count += 1;
        if snippet.is_empty() {
            snippet = excerpt(body, needle);
        }
    }
    (count > 0).then_some(ContentHit { count, snippet })
}

/// 以命中位置为中心截一段，压平空白——列表行是单行渲染的。
fn excerpt(body: &str, needle: &str) -> String {
    let lower = body.to_lowercase();
    let at = lower.find(needle).unwrap_or(0);
    // 半窗在左：命中落在片段中段，上下文才看得出来。
    let half = SEARCH_SNIPPET_CHARS / 2;
    let start = at.saturating_sub(half);
    let mut piece: String = body
        .chars()
        .skip(byte_to_char(body, start))
        .take(SEARCH_SNIPPET_CHARS)
        .collect();
    piece = piece.split_whitespace().collect::<Vec<_>>().join(" ");
    if start > 0 {
        piece = format!("…{piece}");
    }
    if byte_to_char(body, at) + SEARCH_SNIPPET_CHARS < body.chars().count() {
        piece.push('…');
    }
    piece
}

/// 字节偏移 → 字符偏移。`at` 来自 `to_lowercase()` 的查找结果，与原文的
/// 字节边界不对应（大小写折叠可能改变长度），所以按字节位置向下取整到
/// 最近的安全边界，再换算成字符数。
fn byte_to_char(text: &str, at: usize) -> usize {
    text.get(..at).map_or_else(
        || text.char_indices().take_while(|(i, _)| *i < at).count(),
        |prefix| prefix.chars().count(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpt_centres_the_hit_and_flattens_whitespace() {
        let body = format!("{} 关键的词{}", "前".repeat(200), "后".repeat(200));
        let piece = excerpt(&body, "关键的词");
        assert!(piece.contains("关键的词"), "{piece}");
        assert!(!piece.contains('\n'));
        assert!(piece.starts_with('…') && piece.ends_with('…'));
    }

    #[test]
    fn excerpt_keeps_a_short_body_whole() {
        assert_eq!(excerpt("只此一句", "此一"), "只此一句");
    }

    #[test]
    fn empty_query_finds_nothing() {
        assert!(search_contents(Path::new("/nonexistent"), "   ").is_empty());
    }

    #[test]
    fn a_missing_root_is_not_an_error() {
        assert!(search_contents(Path::new("/definitely-not-here"), "x").is_empty());
    }

    /// 只搜 `message` 记录：tool 输出与 reasoning 都在预筛里被剔掉，这正是
    /// "过去的对话里说过什么"和"某次命令输出里碰巧有这个字"的区别。
    #[test]
    fn scans_messages_and_skips_tool_and_reasoning_records() {
        let root = tempfile::tempdir().unwrap();
        let day = root.path().join("2026/12/10");
        std::fs::create_dir_all(&day).unwrap();
        let file = day.join("rollout-2026-12-10T00-00-00-x-1.jsonl");
        let lines = [
            r#"{"timestamp":"t","type":"message","payload":{"role":"user","text":"我们把注册表收成了一个 trait","timestamp":"t"}}"#,
            r#"{"timestamp":"t","type":"message","payload":{"role":"assistant","text":"注册表还差两处","timestamp":"t"}}"#,
            r#"{"timestamp":"t","type":"tool","payload":{"text":"注册表 注册表 注册表"}}"#,
            r#"{"timestamp":"t","type":"reasoning","payload":{"text":"注册表"}}"#,
        ];
        std::fs::write(&file, lines.join("\n")).unwrap();

        let hits = search_contents(root.path(), "注册表");
        let hit = hits.get(&file).expect("会话正文命中");
        assert_eq!(hit.count, 2, "只有两条 message 记录该被计入");
        assert!(hit.snippet.contains("注册表"));

        assert!(search_contents(root.path(), "没有这个词").is_empty());
    }
}

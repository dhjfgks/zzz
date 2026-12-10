//! 工具输出框定与截断。

/// 一次工具输出保留并回传给模型的字节数。约束长命令的 token 成本（和内存）；
/// 被丢弃的尾部会标记截断提示。与 按字节封顶的 exec 输出一致。
pub const TOOL_OUTPUT_MAX_BYTES: usize = 64 * 1024;

/// 一条命中行最多保留的字符数，超出折成 `…`（`grep` 的约定，见它的工具描述）。
///
/// 放在这里而不是搜索 crate 里，是为了让工具描述和实现读同一个数：描述里写的
/// 是它，测试断言描述的也是它，改一处忘另一处会被测试抓住。
pub const TOOL_ROW_MAX_CHARS: usize = 300;

/// 按 的方式为模型框定 `bash` 命令的捕获输出：先一行 `Exit code: N`，
/// 再是（已截断的）输出。退出码为零且输出为空时报告 `(no output)`。
#[must_use]
pub fn format_exec_output(exit_code: Option<i32>, output: &str) -> String {
    let code = match exit_code {
        Some(c) => c.to_string(),
        None => "killed by signal".to_string(),
    };
    let body = if output.trim().is_empty() {
        "(no output)"
    } else {
        output
    };
    format!("Exit code: {code}\n{body}")
}

/// 把 `s` 截断到至多 `max_bytes` 字节（落在字符边界上），返回保留的头部
/// 以及是否有内容被丢弃。用于在工具输出回给模型前限制大小。
#[must_use]
pub fn truncate_output(s: String, max_bytes: usize) -> (String, bool) {
    if s.len() <= max_bytes {
        // 常见情况（多数输出低于上限）：原样返回输入——所有工具结果都经过
        // 这里，这条路径上的复制会让每次 bash/read 调用多出一份完整输出副本。
        return (s, false);
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    // 分配（较小的）保留头部并丢弃大原串，而不是原地截断——`String::truncate`
    // 会让超大容量在输出存活期间一直保留。
    (s[..cut].to_string(), true)
}

/// 搜索输出里路径的统一编码：每个路径都是一个 JSON 字符串。换行、回车、冒号、
/// tab、引号、反斜杠都因此在行格式里无歧义；模型和 UI 都只需按 JSON 字符串读。
#[must_use]
pub fn quote_search_path(path: &str) -> String {
    serde_json::to_string(path).unwrap_or_else(|_| format!("{path:?}"))
}

/// 解析搜索输出行开头的 JSON 字符串路径，返回 `(path, rest)`；`rest` 从
/// 字符串后面的字节开始（grep 行通常是 `:line:text`）。不是引号开头时返回
/// `None`，调用方可以退回旧的未引用格式（旧 rollout、旧工具输出）。
#[must_use]
pub fn split_quoted_path(row: &str) -> Option<(String, &str)> {
    if !row.starts_with('"') {
        return None;
    }
    let mut stream = serde_json::Deserializer::from_str(row).into_iter::<String>();
    let path = stream.next()?.ok()?;
    Some((path, &row[stream.byte_offset()..]))
}

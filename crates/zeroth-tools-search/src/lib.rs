//! The `glob` and `grep` tools.
//!
//! Two backends, one result shape. When `rg` is on `PATH` it does the walking
//! and the matching (the private `ripgrep` module), because it reads `.gitignore` and skips
//! build output — on this repository that is 918 files instead of 2,489, and
//! 1.8 KB of hits instead of 482 KB. Without it, the native walker here does
//! the same job: no external dependency, the cancel token honoured between
//! files, and the byte cap the schema crate sets.
//!
//! Both paths then pass through [`clip_row`], which is the bug this module used
//! to have: one minified 20 KB JSONL line could eat the whole 64 KB budget and
//! silently push every useful hit out of the result.

use std::path::Path;

use zeroth_model::cancel::CancelToken;
use zeroth_tools::TOOL_OUTPUT_MAX_BYTES;
use zeroth_tools::ToolOutcome;
use zeroth_tools::{quote_search_path, split_quoted_path};

mod ripgrep;

/// 搜索是否走 `rg`（PATH 里有它、且没有 `ZEROTH_SEARCH=native`）。给测试与
/// 诊断用；`/status` 之后可以把它显示出来。
pub use ripgrep::available as ripgrep_available;

/// A one-tool argument-parse error → a model-facing failure outcome.
pub fn arg_error(err: String) -> ToolOutcome {
    ToolOutcome::error(err)
}

pub fn resolve_search_root(raw: Option<&str>, work_dir: &Path) -> std::path::PathBuf {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => {
            let candidate = Path::new(p);
            if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                work_dir.join(candidate)
            }
        }
        None => work_dir.to_path_buf(),
    }
}

/// 一条命中最多保留这么多字符，超出部分折成一个 `…`。
///
/// 300 是量出来的：本仓库最长的命中行是 `experiments/` 下一份 20 KB 的
/// minified JSONL。不限长时，四条这样的行就把 64 KB 的预算吃光，后面的真命中
/// 全被丢掉——模型看到的是一屏噪音加省略号。`rg` 自己的 `--max-columns` 解决
/// 的是同一件事。数值由 [`zeroth_tools::TOOL_ROW_MAX_CHARS`] 定义，工具描述也
/// 引用同一个数。
pub const MAX_ROW_CHARS: usize = zeroth_tools::TOOL_ROW_MAX_CHARS;

/// 把一条命中行裁到 [`MAX_ROW_CHARS`] 个字符（按字符边界，不切坏 UTF-8）。
#[must_use]
pub fn clip_row(row: &str) -> String {
    if row.chars().count() <= MAX_ROW_CHARS {
        return row.to_owned();
    }
    let mut clipped: String = row.chars().take(MAX_ROW_CHARS).collect();
    clipped.push('…');
    clipped
}

/// 两条后端共用的收尾：按 `glob` 过滤、逐行裁剪、套上条数和字节上限。
///
/// `rows` 是 `rel:line:text` 形状的原始命中，顺序即输出顺序。
fn collapse(rows: Vec<String>, glob: Option<&str>, limit: usize) -> ToolOutcome {
    let mut kept: Vec<String> = Vec::new();
    let mut total = 0usize;
    let mut bytes = 0usize;
    for row in rows {
        if let Some(pattern) = glob {
            // 路径现在总是 JSON 字符串；旧 rollout 仍是 `path:line:text`。
            let rel = split_quoted_path(&row).map_or_else(
                || row.split(':').next().unwrap_or("").to_string(),
                |(path, _)| path,
            );
            let name = rel.rsplit('/').next().unwrap_or(&rel);
            if !(glob_match(pattern, &rel) || glob_match(pattern, name)) {
                continue;
            }
        }
        total += 1;
        if kept.len() < limit && bytes < TOOL_OUTPUT_MAX_BYTES {
            let clipped = clip_row(&row);
            bytes += clipped.len() + 1;
            kept.push(clipped);
        }
    }
    if kept.is_empty() {
        return ToolOutcome::ok("(no matches)");
    }
    let truncated = total > kept.len();
    if truncated {
        kept.push(format!(
            "… ({total} total matches, showing first {})",
            kept.len()
        ));
    }
    let (output, byte_trunc) =
        zeroth_tools::truncate_output(kept.join("\n"), TOOL_OUTPUT_MAX_BYTES);
    ToolOutcome::ok(output).with_truncated(truncated || byte_trunc)
}

/// 支持 `*`、`**` 与 `?` 的轻量级路径通配匹配器（按 `/` 分段）。
///
/// macOS 的 APFS 把名字存成 NFD，而模型/用户常写 NFC。`read`/`open` 走
/// 文件系统是归一化不敏感的，匹配也必须如此，否则同一个文件在 glob 和 read
/// 上是两种结果。只在 macOS 上把 pattern 与 path 都折到 NFC；Linux 保持字节
/// 语义（那边 NFC/NFD 是两个不同的名字）。
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern = for_match(pattern);
    let text = for_match(text);
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_match_chars(&p, &t)
}

#[cfg(target_os = "macos")]
fn for_match(text: &str) -> std::borrow::Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;
    std::borrow::Cow::Owned(text.nfc().collect())
}

#[cfg(not(target_os = "macos"))]
fn for_match(text: &str) -> std::borrow::Cow<'_, str> {
    std::borrow::Cow::Borrowed(text)
}

pub fn walk_files(
    root: &Path,
    base: &Path,
    cancel: &CancelToken,
    out: &mut Vec<(String, std::path::PathBuf)>,
    max_files: usize,
) {
    if cancel.is_cancelled() || out.len() >= max_files {
        return;
    }
    if root.is_file() {
        let rel = root
            .strip_prefix(base)
            .unwrap_or(root)
            .to_string_lossy()
            .replace('\\', "/");
        out.push((rel, root.to_path_buf()));
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        if cancel.is_cancelled() || out.len() >= max_files {
            return;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !SKIP_DIRS.contains(&name.as_ref()) {
                dirs.push(path);
            }
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    for dir in dirs {
        walk_files(&dir, base, cancel, out, max_files);
        if out.len() >= max_files {
            break;
        }
    }
}

pub fn is_plain_literal(pattern: &str) -> bool {
    !pattern.is_empty()
        && !pattern.bytes().any(|b| {
            matches!(
                b,
                b'.' | b'*'
                    | b'+'
                    | b'?'
                    | b'['
                    | b']'
                    | b'('
                    | b')'
                    | b'{'
                    | b'}'
                    | b'|'
                    | b'^'
                    | b'$'
                    | b'\\'
            )
        })
}

/// 文件清单里出现过的全部祖先目录，去重后按字典序。
///
/// 只保留**有文件落在里面**的目录：空目录 git 不跟踪，也就不在项目对源码的
/// 认知里（与 `rg --files` 的 ignore 语义同源）。
fn directories_of(files: &[String]) -> Vec<String> {
    let mut dirs: Vec<String> = files
        .iter()
        .flat_map(|rel| {
            let mut out = Vec::new();
            let mut rest = rel.as_str();
            while let Some((parent, _)) = rest.rsplit_once('/') {
                out.push(parent.to_string());
                rest = parent;
            }
            out
        })
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// 按 `sort` 排好匹配（默认字典序）。`mtime` 走文件的修改时间，新的在前——
/// "最近改过哪些文件"是最常见的一问，而字典序在这种问题上只给出无关的名字。
///
/// 排序在截断**之前**，否则 `limit` 会先砍掉刚改过的那些。路径用
/// `symlink_metadata` 取时间：软链接不该被跟随，否则一个环就能把这里挂住；
/// 取不到时间（比如刚被删掉）的排在最后，顺序仍是确定的。
fn sort_matches(matches: &mut [String], root: &Path, sort: Option<&str>) {
    if !matches!(sort, Some("mtime" | "modified" | "newest")) {
        matches.sort();
        return;
    }
    let stamp = |rel: &String| {
        std::fs::symlink_metadata(root.join(rel))
            .and_then(|meta| meta.modified())
            .ok()
    };
    let mut keyed: Vec<(Option<std::time::SystemTime>, String)> = matches
        .iter()
        .map(|rel| (stamp(rel), rel.clone()))
        .collect();
    keyed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (slot, (_, rel)) in matches.iter_mut().zip(keyed) {
        *slot = rel;
    }
}

pub fn run_glob(arguments: &str, work_dir: &Path, cancel: &CancelToken) -> ToolOutcome {
    let args: zeroth_tools::GlobArgs = match zeroth_tools::parse_args(arguments) {
        Ok(args) => args,
        Err(err) => return arg_error(err),
    };
    if args.pattern.trim().is_empty() {
        return ToolOutcome::error("glob pattern must not be empty");
    }
    let root = resolve_search_root(args.path.as_deref(), work_dir);
    if !root.exists() {
        return ToolOutcome::error(format!("search path does not exist: {}", root.display()));
    }
    let limit = args.limit.unwrap_or(200).clamp(1, 2_000);
    // `rg --files` first: it reads `.gitignore`, so the list is the user's own
    // idea of what the project contains. The native walker is the fallback.
    let relatives: Vec<String> = match ripgrep::files(&root, 50_000, args.include_ignored, cancel) {
        Some(found) => found,
        None => {
            let mut files = Vec::new();
            walk_files(&root, &root, cancel, &mut files, 50_000);
            files.into_iter().map(|(rel, _)| rel).collect()
        }
    };
    if cancel.is_cancelled() {
        return ToolOutcome::error("Interrupted by user");
    }
    // 只要目录时，从文件清单反推祖先目录：`rg --files` 只列文件，但目录的
    // ignore 语义与文件同源，比另起一次遍历（还要自己实现 .gitignore）更一致。
    // 空目录不在 git 里，所以这里也看不到它们——这正是"项目认为的源码"。
    let candidates: Vec<String> = if args.directories_only {
        directories_of(&relatives)
    } else {
        relatives
    };
    let mut matches: Vec<String> = candidates
        .into_iter()
        .filter(|rel| glob_match(&args.pattern, rel))
        .collect();
    sort_matches(&mut matches, &root, args.sort.as_deref());
    let total = matches.len();
    if total == 0 {
        return ToolOutcome::ok("(no matches)");
    }
    let truncated = total > limit;
    if truncated {
        matches.truncate(limit);
        matches.push(format!(
            "… ({} total matches, truncated to {})",
            total, limit
        ));
    }
    let rows: Vec<String> = matches
        .into_iter()
        .map(|path| {
            // 尾部截断提示不是文件路径，保持原样；真实路径一律 JSON 字符串。
            if path.starts_with('…') {
                path
            } else {
                quote_search_path(&path)
            }
        })
        .collect();
    let (output, byte_trunc) =
        zeroth_tools::truncate_output(rows.join("\n"), TOOL_OUTPUT_MAX_BYTES);
    ToolOutcome::ok(output).with_truncated(truncated || byte_trunc)
}

pub fn run_grep(arguments: &str, work_dir: &Path, cancel: &CancelToken) -> ToolOutcome {
    let args: zeroth_tools::GrepArgs = match zeroth_tools::parse_args(arguments) {
        Ok(args) => args,
        Err(err) => return arg_error(err),
    };
    if args.pattern.is_empty() {
        return ToolOutcome::error("grep pattern must not be empty");
    }
    let case_insensitive = args.case_insensitive.unwrap_or(false);
    let plain_literal = !case_insensitive && is_plain_literal(&args.pattern);
    let re = if plain_literal {
        None
    } else {
        match regex::RegexBuilder::new(&args.pattern)
            .case_insensitive(case_insensitive)
            .build()
        {
            Ok(re) => Some(re),
            Err(err) => return ToolOutcome::error(format!("invalid regex pattern: {err}")),
        }
    };
    let root = resolve_search_root(args.path.as_deref(), work_dir);
    if !root.exists() {
        return ToolOutcome::error(format!("search path does not exist: {}", root.display()));
    }
    let limit = args.limit.unwrap_or(100).clamp(1, 500);
    let context = args.context.unwrap_or(0).min(5);
    let glob_filter = args.glob.as_deref();
    // `rg` first (see the module docs). Its output is the same
    // `rel:line:text` shape, so the same finisher applies.
    if let Some(rows) = ripgrep::grep(
        &root,
        &args.pattern,
        plain_literal,
        case_insensitive,
        args.include_ignored,
        context,
        cancel,
    ) {
        if cancel.is_cancelled() {
            return ToolOutcome::error("Interrupted by user");
        }
        return collapse(rows, glob_filter, limit);
    }
    let mut files = Vec::new();
    walk_files(&root, &root, cancel, &mut files, 50_000);
    if cancel.is_cancelled() {
        return ToolOutcome::error("Interrupted by user");
    }
    let filtered: Vec<(String, std::path::PathBuf)> = files
        .into_iter()
        .filter(|(rel, path)| {
            if let Some(gf) = glob_filter {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(rel);
                glob_match(gf, rel) || glob_match(gf, name)
            } else {
                true
            }
        })
        .collect();

    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 8)
        .min(filtered.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found_hits = std::sync::atomic::AtomicUsize::new(0);
    let mut per_worker: Vec<Vec<(usize, Vec<String>)>> = (0..workers).map(|_| Vec::new()).collect();
    let pattern_lit = args.pattern.as_str();
    std::thread::scope(|scope| {
        for slot in &mut per_worker {
            scope.spawn(|| {
                loop {
                    if cancel.is_cancelled()
                        || found_hits.load(std::sync::atomic::Ordering::Relaxed) >= limit
                    {
                        break;
                    }
                    let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((rel, path)) = filtered.get(idx) else {
                        break;
                    };
                    let Ok(meta) = std::fs::metadata(path) else {
                        continue;
                    };
                    if meta.len() > MAX_GREP_FILE_BYTES {
                        continue;
                    }
                    let Ok(bytes) = std::fs::read(path) else {
                        continue;
                    };
                    let probe = &bytes[..bytes.len().min(1024)];
                    if probe.contains(&0) {
                        continue;
                    }
                    let text = String::from_utf8_lossy(&bytes);
                    let file_has_hit = match &re {
                        None => text.contains(pattern_lit),
                        Some(re) => re.is_match(&text),
                    };
                    if !file_has_hit {
                        continue;
                    }
                    // Collect the matching line numbers, then widen each by
                    // `context` rows (overlaps merged) so one result carries the
                    // surrounding code instead of sending the reader back for it.
                    let lines: Vec<&str> = text.lines().collect();
                    let mut wanted: Vec<usize> = Vec::new();
                    for (line_idx, line) in lines.iter().enumerate() {
                        let matched = match &re {
                            None => line.contains(pattern_lit),
                            Some(re) => re.is_match(line),
                        };
                        if matched {
                            let lo = line_idx.saturating_sub(context);
                            let hi = (line_idx + context).min(lines.len().saturating_sub(1));
                            for at in lo..=hi {
                                wanted.push(at);
                            }
                        }
                    }
                    wanted.sort_unstable();
                    wanted.dedup();
                    let mut file_hits: Vec<String> = Vec::with_capacity(wanted.len());
                    for at in wanted {
                        file_hits.push(format!(
                            "{}:{}:{}",
                            quote_search_path(rel),
                            at + 1,
                            lines[at]
                        ));
                    }
                    if !file_hits.is_empty() {
                        found_hits.fetch_add(file_hits.len(), std::sync::atomic::Ordering::Relaxed);
                        slot.push((idx, file_hits));
                    }
                }
            });
        }
    });
    if cancel.is_cancelled() {
        return ToolOutcome::error("Interrupted by user");
    }
    let mut matched_files: Vec<(usize, Vec<String>)> = per_worker.into_iter().flatten().collect();
    matched_files.sort_by_key(|(idx, _)| *idx);
    let rows: Vec<String> = matched_files
        .into_iter()
        .flat_map(|(_, file_hits)| file_hits)
        .collect();
    collapse(rows, glob_filter, limit)
}

pub const MAX_GREP_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", ".venv", "__pycache__"];

/// 按 `/` 分段匹配通配符切片，正确处理 `**` 跨零个或多个目录段的情形。
pub fn glob_match_chars(p: &[char], t: &[char]) -> bool {
    let p_segs: Vec<&[char]> = p.split(|&c| c == '/').collect();
    let t_segs: Vec<&[char]> = t.split(|&c| c == '/').collect();
    match_segments(&p_segs, &t_segs)
}

fn match_segments(p_segs: &[&[char]], t_segs: &[&[char]]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);
    while ti < t_segs.len() {
        if pi < p_segs.len() && p_segs[pi] == ['*', '*'] {
            star_pi = Some(pi + 1);
            star_ti = ti;
            pi += 1;
        } else if pi < p_segs.len() && match_one_segment(p_segs[pi], t_segs[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            star_ti += 1;
            ti = star_ti;
            pi = sp;
        } else {
            return false;
        }
    }
    while pi < p_segs.len() && p_segs[pi] == ['*', '*'] {
        pi += 1;
    }
    pi == p_segs.len()
}

fn match_one_segment(p: &[char], t: &[char]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi + 1);
            star_ti = ti;
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            star_ti += 1;
            ti = star_ti;
            pi = sp;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "zeroth_search_test_{prefix}_{}_{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn glob_match_handles_single_and_double_star() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "src/main.rs"));
        assert!(glob_match("**/*.rs", "src/main.rs"));
        assert!(glob_match("src/**/lib.rs", "src/a/b/lib.rs"));
        assert!(!glob_match("src/*.rs", "src/a/lib.rs"));
    }

    /// `sort: "mtime"` 新的在前，且在 `limit` **之前**排——否则被砍掉的正好是
    /// 刚改过的那些，这个参数就没有意义了。
    #[test]
    fn run_glob_sorts_by_mtime_newest_first_before_truncating() {
        let dir = TempDir::new("glob_mtime");
        fs::create_dir_all(dir.0.join("src")).unwrap();
        let old = dir.0.join("src/old.rs");
        let new = dir.0.join("src/new.rs");
        fs::write(&old, "").unwrap();
        fs::write(&new, "").unwrap();
        // 把 old 的时间拨回一小时；文件系统时间戳精度不一，给足间隔。
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(past)
            .unwrap();

        let cancel = CancelToken::new();
        let sorted = run_glob(r#"{"pattern":"**/*.rs","sort":"mtime"}"#, &dir.0, &cancel);
        assert!(sorted.ok, "{}", sorted.output);
        let new_at = sorted.output.find("src/new.rs").unwrap();
        let old_at = sorted.output.find("src/old.rs").unwrap();
        assert!(
            new_at < old_at,
            "mtime 排序应把新文件排在前面: {}",
            sorted.output
        );

        // limit 1 留下的必须是新文件——排序发生在截断之前。
        let limited = run_glob(
            r#"{"pattern":"**/*.rs","sort":"mtime","limit":1}"#,
            &dir.0,
            &cancel,
        );
        assert!(limited.truncated);
        assert!(limited.output.contains("src/new.rs"), "{}", limited.output);
    }

    /// `directories_only`：目录由"有文件落在其中"反推，所以空的 `target/` 之类
    /// 不会冒出来，而 `src/auth`、`src` 都在。
    #[test]
    fn run_glob_lists_directories_only() {
        let dir = TempDir::new("glob_dirs");
        fs::create_dir_all(dir.0.join("src/auth")).unwrap();
        fs::create_dir_all(dir.0.join("empty")).unwrap();
        fs::write(dir.0.join("src/auth/token.rs"), "").unwrap();
        fs::write(dir.0.join("src/lib.rs"), "").unwrap();

        let cancel = CancelToken::new();
        let out = run_glob(
            r#"{"pattern":"src/**","directories_only":true}"#,
            &dir.0,
            &cancel,
        );
        assert!(out.ok, "{}", out.output);
        assert!(out.output.contains("src/auth"), "{}", out.output);
        assert!(!out.output.contains("token.rs"), "文件不该出现在目录列表里");
        assert!(!out.output.contains("empty"), "空目录不该出现");
    }

    #[test]
    fn directories_of_is_deduped_and_sorted() {
        let dirs = directories_of(&[
            "src/a/one.rs".to_string(),
            "src/a/two.rs".to_string(),
            "src/lib.rs".to_string(),
        ]);
        assert_eq!(dirs, vec!["src".to_string(), "src/a".to_string()]);
    }

    #[test]
    fn run_glob_skips_ignored_dirs_and_respects_limit() {
        let dir = TempDir::new("glob");
        fs::create_dir_all(dir.0.join("src")).unwrap();
        fs::create_dir_all(dir.0.join("target/debug")).unwrap();
        fs::create_dir_all(dir.0.join(".git")).unwrap();
        fs::write(dir.0.join("src/a.rs"), "").unwrap();
        fs::write(dir.0.join("src/b.rs"), "").unwrap();
        fs::write(dir.0.join("target/debug/c.rs"), "").unwrap();
        fs::write(dir.0.join(".git/d.rs"), "").unwrap();

        let cancel = CancelToken::new();
        let ok = run_glob(r#"{"pattern":"**/*.rs"}"#, &dir.0, &cancel);
        assert!(ok.ok);
        assert!(ok.output.contains("src/a.rs"));
        assert!(ok.output.contains("src/b.rs"));
        assert!(!ok.output.contains("target/"));
        assert!(!ok.output.contains(".git/"));

        let limited = run_glob(r#"{"pattern":"**/*.rs","limit":1}"#, &dir.0, &cancel);
        assert!(limited.truncated);
        assert!(limited.output.contains("truncated to 1"));
    }

    #[test]
    fn run_grep_searches_regex_case_and_glob_filter() {
        let dir = TempDir::new("grep");
        fs::create_dir_all(dir.0.join("src")).unwrap();
        fs::write(
            dir.0.join("src/lib.rs"),
            "pub fn Alpha() {}\nfn beta() {}\n",
        )
        .unwrap();
        fs::write(dir.0.join("notes.txt"), "alpha in notes\n").unwrap();

        let cancel = CancelToken::new();
        let out = run_grep(
            r#"{"pattern":"alpha","case_insensitive":true,"glob":"*.rs"}"#,
            &dir.0,
            &cancel,
        );
        assert!(out.ok);
        assert!(out.output.contains("\"src/lib.rs\":1:pub fn Alpha() {}"));
        assert!(!out.output.contains("notes.txt"));

        let empty = run_grep(r#"{"pattern":""}"#, &dir.0, &cancel);
        assert!(!empty.ok);

        let cancelled = CancelToken::new();
        cancelled.cancel();
        let aborted = run_grep(r#"{"pattern":"alpha"}"#, &dir.0, &cancelled);
        assert!(!aborted.ok);
    }

    #[test]
    fn run_glob_and_grep_respect_include_ignored_flag() {
        let dir = TempDir::new("include_ignored");
        fs::create_dir_all(dir.0.join("src")).unwrap();
        fs::create_dir_all(dir.0.join("ignored")).unwrap();
        fs::create_dir_all(dir.0.join(".hidden")).unwrap();
        fs::write(dir.0.join(".gitignore"), "ignored/\n").unwrap();
        fs::write(dir.0.join("src/main.rs"), "const HIT: i32 = 1;\n").unwrap();
        fs::write(dir.0.join("ignored/extra.rs"), "const HIT: i32 = 2;\n").unwrap();
        fs::write(dir.0.join(".hidden/cfg.rs"), "const HIT: i32 = 3;\n").unwrap();

        let cancel = CancelToken::new();
        let default_glob = run_glob(r#"{"pattern":"**/*.rs"}"#, &dir.0, &cancel);
        assert!(default_glob.ok);
        assert!(default_glob.output.contains("src/main.rs"));
        if ripgrep::available() {
            assert!(!default_glob.output.contains("ignored/extra.rs"));
            assert!(!default_glob.output.contains(".hidden/cfg.rs"));
        }

        let full_glob = run_glob(
            r#"{"pattern":"**/*.rs","include_ignored":true}"#,
            &dir.0,
            &cancel,
        );
        assert!(full_glob.ok);
        assert!(full_glob.output.contains("ignored/extra.rs"));
        assert!(full_glob.output.contains(".hidden/cfg.rs"));

        let full_grep = run_grep(
            r#"{"pattern":"HIT","include_ignored":true}"#,
            &dir.0,
            &cancel,
        );
        assert!(full_grep.ok);
        assert!(full_grep.output.contains("\"ignored/extra.rs\":1:"));
        assert!(full_grep.output.contains("\".hidden/cfg.rs\":1:"));
    }

    #[test]
    fn context_widens_each_hit_and_merges_overlaps() {
        // One match should carry its neighbours, and two matches whose windows
        // overlap must not repeat the shared rows.
        let dir = TempDir::new("ctx");
        fs::write(
            dir.0.join("a.txt"),
            "one\ntwo\nNEEDLE\nfour\nfive\nsix\nNEEDLE\nseven\n",
        )
        .unwrap();
        let cancel = CancelToken::new();

        let bare = run_grep(r#"{"pattern":"NEEDLE"}"#, &dir.0, &cancel);
        assert_eq!(bare.output.lines().count(), 2, "{}", bare.output);

        let wide = run_grep(r#"{"pattern":"NEEDLE","context":1}"#, &dir.0, &cancel);
        let lines: Vec<&str> = wide.output.lines().collect();
        // NEEDLE at rows 3 and 7, one either side: 2,3,4 and 6,7,8 — six rows,
        // in file order.
        assert_eq!(lines.len(), 6, "{}", wide.output);
        assert!(wide.output.contains("two"), "{}", wide.output);
        assert!(wide.output.contains("six"), "{}", wide.output);

        // Overlapping windows must not repeat the row they share: matches at 3
        // and 5 with one line of context both want row 4.
        let dir = TempDir::new("ctxoverlap");
        fs::write(dir.0.join("b.txt"), "one\ntwo\nNEEDLE\nfour\nNEEDLE\nsix\n").unwrap();
        let wide = run_grep(r#"{"pattern":"NEEDLE","context":1}"#, &dir.0, &cancel);
        let rows: Vec<&str> = wide.output.lines().collect();
        assert_eq!(
            rows.len(),
            5,
            "2,3,4,5,6 exactly once each: {}",
            wide.output
        );
        assert_eq!(
            rows.iter().filter(|l| l.ends_with(":four")).count(),
            1,
            "the shared row must appear once: {}",
            wide.output
        );
    }

    #[test]
    fn glob_and_grep_quote_pathological_names_without_splitting_rows() {
        let dir = TempDir::new("pathological");
        fs::write(dir.0.join("a\nb.rs"), "one\nneedle\n").unwrap();
        fs::write(dir.0.join("a:b.rs"), "one\nneedle\n").unwrap();
        fs::write(dir.0.join("spoof:2:needle-fake.rs"), "one\nneedle\n").unwrap();
        let cancel = CancelToken::new();

        let glob = run_glob(r#"{"pattern":"**/*.rs"}"#, &dir.0, &cancel);
        assert!(glob.ok, "{glob:?}");
        assert_eq!(
            glob.output.lines().count(),
            3,
            "each file is one row: {:?}",
            glob.output
        );
        let mut names: Vec<String> = glob
            .output
            .lines()
            .map(|row| {
                let (path, rest) = zeroth_tools::split_quoted_path(row)
                    .unwrap_or_else(|| panic!("unquoted glob row: {row:?}"));
                assert!(rest.is_empty(), "glob row has a tail: {row:?}");
                path
            })
            .collect();
        names.sort();
        assert_eq!(names, ["a\nb.rs", "a:b.rs", "spoof:2:needle-fake.rs"]);

        let grep = run_grep(r#"{"pattern":"needle"}"#, &dir.0, &cancel);
        assert!(grep.ok, "{grep:?}");
        assert_eq!(
            grep.output.lines().count(),
            3,
            "each file is one row: {:?}",
            grep.output
        );
        for row in grep.output.lines() {
            let (path, rest) = zeroth_tools::split_quoted_path(row)
                .unwrap_or_else(|| panic!("unquoted grep row: {row:?}"));
            assert!(
                matches!(
                    path.as_str(),
                    "a\nb.rs" | "a:b.rs" | "spoof:2:needle-fake.rs"
                ),
                "wrong decoded path: {row:?}"
            );
            assert!(rest.starts_with(":2:needle"), "wrong tail: {row:?}");
        }
    }

    #[test]
    fn a_glob_filter_sees_through_the_quoted_path() {
        let dir = TempDir::new("quoted_glob");
        fs::write(dir.0.join("a:b.rs"), "needle\n").unwrap();
        fs::write(dir.0.join("skip.txt"), "needle\n").unwrap();
        let cancel = CancelToken::new();
        let out = run_grep(r#"{"pattern":"needle","glob":"*.rs"}"#, &dir.0, &cancel);
        assert!(out.ok, "{out:?}");
        assert_eq!(out.output.lines().count(), 1, "{}", out.output);
        let (path, _) = zeroth_tools::split_quoted_path(out.output.trim()).expect("quoted");
        assert_eq!(path, "a:b.rs");
    }

    #[test]
    fn macos_normalizes_apfs_names_for_matching() {
        if cfg!(target_os = "macos") {
            assert!(glob_match("café.rs", "cafe\u{301}.rs"));
            assert!(glob_match("cafe\u{301}.rs", "café.rs"));
        } else {
            assert!(
                !glob_match("café.rs", "cafe\u{301}.rs"),
                "Linux keeps NFC and NFD as different names"
            );
        }
    }
}

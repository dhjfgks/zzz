use std::time::Instant;
use zeroth_tools_memory::{MemoryIndex, RECALL_BYTE_BUDGET, recall_entries};

fn sample(n: usize) -> String {
    let topics = [
        "cargo test needs RUSTFLAGS for pty",
        "smoke phase fullscreen capture",
        "git commit coauthor trailer",
        "memory index search recall",
        "theme palette text color",
        "session lease occupied rollout",
        "thinking ladder muse ember",
        "stream render cache prefix",
    ];
    let mut out = String::from("# Project memory\n");
    for i in 0..n {
        if i % 97 == 0 {
            out.push_str(&format!("\n## Section{}\n", i / 97));
        }
        let src = if i % 11 == 0 { "[u] " } else { "[a] " };
        out.push_str(&format!(
            "- {src}{} case {i} number{i} <!--m:c=2026-01-01;u=2026-01-01-->\n",
            topics[i % topics.len()]
        ));
    }
    out
}

fn main() {
    for n in [100usize, 500, 2000] {
        let text = sample(n);
        let query = "thinking ladder muse ember";
        let start = Instant::now();
        let mut total = 0usize;
        for _ in 0..50 {
            total += zeroth_tools_memory::search_entries(&text, query, 20).len();
        }
        let search_ms = start.elapsed().as_secs_f64() * 1000.0 / 50.0;
        let index = MemoryIndex::build(&text);
        let idx_start = Instant::now();
        let mut idx_hits = 0usize;
        for _ in 0..50 {
            idx_hits += index.search(query, 20).len();
        }
        let idx_ms = idx_start.elapsed().as_secs_f64() * 1000.0 / 50.0;
        let _ = idx_hits;
        let _ = idx_hits;
        let recalled = recall_entries(&text, "tmux smoke capture fix", RECALL_BYTE_BUDGET);
        let recalled_bytes: usize = recalled.iter().map(|e| e.text.len() + 6).sum();
        let section = zeroth_tools_memory::memory_section(
            zeroth_tools_memory::Scope::Project,
            std::path::Path::new("memory.md"),
            &text,
        )
        .unwrap_or_default();
        println!(
            "n={n} bytes={} search_ms_per_call={search_ms:.3} hits50={total} inline_section_bytes={} index_ms_per_call={idx_ms:.3} recall_bytes={recalled_bytes}",
            text.len(),
            section.len()
        );
    }
}

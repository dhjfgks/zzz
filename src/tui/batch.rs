//! 在固定数量的工作线程上运行无屏批处理，逐项输出结果。

use std::collections::{HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use zeroth::cli::PrintOptions;
use zeroth::headless::Emit;
use zeroth::permission::PermissionMode;

use super::headless::{self, JobOutcome};
use super::startup::Startup;

/// How many jobs run at once when `--concurrency` is absent. Four keeps the
/// fd use well under the default soft limit (each session's runtime owns a
/// kqueue/epoll descriptor) while still overlapping network-bound turns.
const DEFAULT_CONCURRENCY: usize = 4;

/// One line of the jobs file, after validation.
#[derive(Debug)]
struct Job {
    /// Its position in the file, 1-based — the log file's prefix and the
    /// fallback id.
    index: usize,
    id: String,
    prompt: String,
}

#[derive(serde::Deserialize)]
struct JobLine {
    id: Option<String>,
    prompt: String,
}

/// What the batch writes on stdout per finished job. `exit_code` is the
/// job's own status; a result object with a non-zero code is a completed
/// run that failed, not a missing one.
#[derive(Debug, serde::Serialize)]
struct JobReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    sleep_report: Option<zeroth::headless::SleepReport>,
    id: String,
    exit_code: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<String>,
    num_turns: usize,
    usage: zeroth::headless::RunUsage,
    duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    log: Option<String>,
}

impl JobReport {
    fn new(job: &Job, outcome: JobOutcome, log: Option<PathBuf>) -> Self {
        Self {
            sleep_report: outcome.sleep_report,
            id: job.id.clone(),
            exit_code: outcome.exit_code,
            session_id: outcome.session_id,
            result: outcome.result,
            num_turns: outcome.num_turns,
            usage: outcome.usage,
            duration_ms: outcome.duration_ms,
            log: log.map(|path| path.display().to_string()),
        }
    }
}

/// 普通失败保留首个非零状态；信号中止整个批次，优先于单项错误。
fn batch_status(previous: i32, next: i32) -> i32 {
    if previous == 0 || (!matches!(previous, 130 | 143) && matches!(next, 130 | 143)) {
        next
    } else {
        previous
    }
}

/// 输出不可用时停止领取任务，已开始的会话仍按正常路径清理。
pub(crate) fn run(startup: Startup) -> i32 {
    let options = startup.print.clone().unwrap_or_default();
    let Some(jobs_file) = options.jobs.clone() else {
        eprintln!("{}", zeroth::i18n::tui::jobs_flag_missing());
        return 2;
    };
    let jobs = match read_jobs(&jobs_file) {
        Ok(jobs) => jobs,
        Err(err) => {
            eprintln!("zeroth: {err}");
            return 2;
        }
    };
    // The process-wide facts — config home, first-run seeds and migration,
    // the skill/agent walks, settings, secrets, hooks, and the model inputs —
    // are resolved once here and shared by every worker
    // (`docs/architecture/multithread-core.md`).
    let host = super::host::Host::resolve();
    let out_dir = match options.out_dir.as_deref().map(ensure_dir) {
        Some(Ok(dir)) => Some(dir),
        Some(Err(err)) => {
            eprintln!("zeroth: {err}");
            return 2;
        }
        None => None,
    };
    let workers = options
        .concurrency
        .map_or(DEFAULT_CONCURRENCY, std::num::NonZeroUsize::get)
        .max(1)
        .min(jobs.len());
    if workers > 1 {
        eprintln!("{}", zeroth::i18n::tui::jobs_shared_directory());
    }
    let queue = Mutex::new(VecDeque::from(jobs));
    let (tx, rx) = std::sync::mpsc::sync_channel::<JobReport>(workers);
    let mut exit = 0;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let queue = &queue;
            let options = &options;
            let out_dir = out_dir.as_deref();
            let permission_mode = startup.permission_mode;
            let host = &host;
            scope.spawn(move || {
                loop {
                    let job = {
                        let mut queue = queue.lock().expect("the job queue");
                        queue.pop_front()
                    };
                    let Some(job) = job else {
                        break;
                    };
                    let report = run_job(job, options, out_dir, permission_mode, host);
                    let interrupted = matches!(report.exit_code, 130 | 143);
                    // 结果队列满时发送会等待，先阻止其他线程领取未开始的任务。
                    if interrupted {
                        queue.lock().expect("the job queue").clear();
                    }
                    if tx.send(report).is_err() || interrupted {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut stdout = std::io::stdout().lock();
        let mut output_failed = false;
        for report in rx {
            exit = batch_status(exit, report.exit_code);
            // 继续排空有界队列，避免已启动的工作线程阻塞，并保留信号退出码。
            if output_failed {
                continue;
            }
            let written = match serde_json::to_string(&report) {
                Ok(line) => writeln!(stdout, "{line}")
                    .and_then(|()| stdout.flush())
                    .map_err(|err| {
                        zeroth::i18n::tui::job_log_write_failed("stdout", &err.to_string())
                    }),
                Err(err) => Err(zeroth::i18n::tui::job_result_serialize_failed(
                    &err.to_string(),
                )),
            };
            if let Err(message) = written {
                queue.lock().expect("the job queue").clear();
                output_failed = true;
                exit = batch_status(exit, 1);
                eprintln!("{message}");
            }
        }
    });
    exit
}

/// Run one job on this worker's thread: its own runtime and session, its
/// reporter output captured instead of written to the process's streams.
fn run_job(
    job: Job,
    options: &PrintOptions,
    out_dir: Option<&Path>,
    permission_mode: Option<PermissionMode>,
    host: &super::host::Host,
) -> JobReport {
    let path = out_dir.map(|dir| dir.join(log_name(job.index, &job.id)));
    let finish = capture_log(path.as_deref());
    let job_options = PrintOptions {
        jobs: None,
        concurrency: None,
        out_dir: None,
        ..options.clone()
    };
    let startup = Startup {
        session: None,
        prompt: Some(job.prompt.clone()),
        permission_mode,
        print: Some(job_options),
    };
    let began = Instant::now();
    let outcome = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(headless::run_job(startup, Some(host))),
        Err(err) => {
            eprintln!(
                "{}",
                zeroth::i18n::tui::job_runtime_start_failed(&err.to_string())
            );
            JobOutcome::failed(began)
        }
    };
    let result = finish();
    let log = path.filter(|path| match result {
        Ok(()) => true,
        Err(err) => {
            eprintln!(
                "{}",
                zeroth::i18n::tui::job_log_write_failed(
                    &path.display().to_string(),
                    &err.to_string(),
                )
            );
            false
        }
    });
    JobReport::new(&job, outcome, log)
}

/// 未要求日志时也要接管输出，否则不同任务的内容会混入结果流。
/// 启用日志时只缓存一小段，全部写入成功后才替换目标文件。
fn capture_log(path: Option<&Path>) -> impl FnOnce() -> std::io::Result<()> + '_ {
    use std::{cell::RefCell, io::BufWriter, rc::Rc};
    let log = path.and_then(Path::parent).map(|dir| {
        Rc::new(RefCell::new(
            tempfile::NamedTempFile::new_in(dir).map(BufWriter::new),
        ))
    });
    let writer = log.clone();
    let guard = headless::capture_output(Box::new(move |emits| {
        let Some(writer) = &writer else { return };
        let mut state = writer.borrow_mut();
        let Ok(file) = state.as_mut() else { return };
        for emit in emits {
            let (Emit::Stdout(line) | Emit::Stderr(line)) = emit;
            if let Err(err) = writeln!(file, "{line}") {
                *state = Err(err);
                break;
            }
        }
    }));
    move || {
        drop(guard);
        if let (Some(log), Some(path)) = (log, path) {
            let file = Rc::into_inner(log).expect("capture closed").into_inner()?;
            file.into_inner()
                .map_err(|err| err.into_error())?
                .persist(path)?;
        }
        Ok(())
    }
}

/// Read and validate the JSONL jobs file: one object per line, `prompt`
/// required, `id` optional. Blank lines are skipped; duplicate ids are
/// refused because the log file and the result stream both name jobs by id.
fn read_jobs(path: &Path) -> Result<Vec<Job>, String> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        zeroth::i18n::tui::jobs_read_failed(&path.display().to_string(), &err.to_string())
    })?;
    let mut jobs = Vec::new();
    let mut seen = HashSet::new();
    for (offset, line) in text.lines().enumerate() {
        let number = offset + 1;
        if line.trim().is_empty() {
            continue;
        }
        let parsed: JobLine = serde_json::from_str(line)
            .map_err(|err| format!("{}:{number}: {err}", path.display()))?;
        if parsed.prompt.trim().is_empty() {
            return Err(zeroth::i18n::tui::job_prompt_empty(
                &path.display().to_string(),
                number,
            ));
        }
        let id = parsed
            .id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| format!("job-{number}"));
        if !seen.insert(id.clone()) {
            return Err(zeroth::i18n::tui::job_id_duplicate(
                &path.display().to_string(),
                number,
                &id,
            ));
        }
        jobs.push(Job {
            index: jobs.len() + 1,
            id,
            prompt: parsed.prompt,
        });
    }
    if jobs.is_empty() {
        return Err(zeroth::i18n::tui::jobs_file_empty(
            &path.display().to_string(),
        ));
    }
    Ok(jobs)
}

fn ensure_dir(path: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(path).map_err(|err| {
        zeroth::i18n::tui::jobs_create_dir_failed(&path.display().to_string(), &err.to_string())
    })?;
    Ok(path.to_path_buf())
}

/// A log file name that is safe on every filesystem: the job's file position
/// keeps names unique, and anything but a conservative identifier becomes
/// `_`.
fn log_name(index: usize, id: &str) -> String {
    let mut safe: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() {
        safe.push_str("job");
    }
    format!("{index:03}-{safe}.log")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_takes_precedence_over_earlier_failures() {
        assert_eq!(batch_status(124, 1), 124);
        assert_eq!(batch_status(1, 130), 130);
        assert_eq!(batch_status(124, 143), 143);
        assert_eq!(batch_status(130, 1), 130);
        assert_eq!(batch_status(143, 130), 143);
    }

    #[test]
    fn log_replaces_previous_output_only_after_completion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("job.log");
        std::fs::write(&path, "old").unwrap();
        let finish = capture_log(Some(&path));
        let large = "x".repeat(65536);
        headless::write(&[Emit::Stdout(large.clone()), Emit::Stderr("last".into())]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        finish().unwrap();
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!("{large}\nlast\n")
        );
    }

    fn jobs_file(contents: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "zeroth-jobs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("jobs.jsonl");
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn a_jobs_file_needs_a_prompt_and_unique_ids() {
        let path = jobs_file("{\"prompt\":\"one\"}\n\n{\"id\":\"b\",\"prompt\":\"two\"}\n");
        let jobs = read_jobs(&path).unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].id, "job-1", "a missing id falls back to its line");
        assert_eq!(jobs[1].id, "b");
        std::fs::remove_dir_all(path.parent().unwrap()).ok();

        let path = jobs_file("{\"prompt\":\"\"}\n");
        assert!(read_jobs(&path).unwrap_err().contains("must not be empty"));
        std::fs::remove_dir_all(path.parent().unwrap()).ok();

        let path = jobs_file("{\"id\":\"a\",\"prompt\":\"x\"}\n{\"id\":\"a\",\"prompt\":\"y\"}\n");
        assert!(read_jobs(&path).unwrap_err().contains("duplicate job id"));
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn a_log_name_keeps_jobs_apart() {
        assert_eq!(log_name(3, "a/b"), "003-a_b.log");
        assert_eq!(log_name(1, ""), "001-job.log");
    }
}

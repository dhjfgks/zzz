//! 记录未结算回合的最后阶段。只提供会话选择，不保存命令或重放操作。

use std::path::{Path, PathBuf};

use super::{Session, conversation::Conversation, lease::SessionLease};
use zeroth::i18n::{Lang, lang};

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Debug)]
pub(super) enum Phase {
    Model,
    Tool,
    Approval,
    Question,
    Agents,
}

impl Phase {
    fn label(self) -> &'static str {
        match (lang(), self) {
            (Lang::Zh, Self::Model) => "中断·模型回复",
            (Lang::Zh, Self::Tool) => "中断·执行工具",
            (Lang::Zh, Self::Approval) => "中断·等待授权",
            (Lang::Zh, Self::Question) => "中断·等待回答",
            (Lang::Zh, Self::Agents) => "中断·子代理",
            (Lang::En, Self::Model) => "Interrupted: model",
            (Lang::En, Self::Tool) => "Interrupted: tool",
            (Lang::En, Self::Approval) => "Interrupted: approval",
            (Lang::En, Self::Question) => "Interrupted: question",
            (Lang::En, Self::Agents) => "Interrupted: agents",
        }
    }
}

fn marker(root: &Path, path: &Path) -> Option<PathBuf> {
    Some(
        root.join(".pending")
            .join(path.file_name()?)
            .with_extension("state"),
    )
}

pub(super) fn phase(root: Option<&Path>, path: &Path) -> Option<Phase> {
    let file = marker(root?, path)?;
    let mut input = std::fs::File::open(file).ok()?;
    let mut bytes = [0; 32];
    let n = std::io::Read::read(&mut input, &mut bytes).ok()?;
    serde_json::from_slice(&bytes[..n]).ok()
}

pub(super) fn record(root: &Path, path: &Path, phase: Option<Phase>) -> std::io::Result<()> {
    let Some(target) = marker(root, path) else {
        return Ok(());
    };
    let Some(phase) = phase else {
        return match std::fs::remove_file(target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    };
    let dir = root.join(".pending");
    std::fs::create_dir_all(&dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, &phase)?;
    temp.persist(target)?;
    Ok(())
}

impl Conversation {
    pub(super) fn sync_recovery(&mut self) {
        let phase = if self.app.permission().is_some() {
            Some(Phase::Approval)
        } else if self.app.ask().is_some() {
            Some(Phase::Question)
        } else if self.inflight.is_some() {
            Some(if self.clocks.command_start.is_some() {
                Phase::Tool
            } else {
                Phase::Model
            })
        } else if self.app.agents().iter().any(zeroth::herdr::agent_busy) {
            Some(Phase::Agents)
        } else {
            None
        };
        self.recorder.record_phase(phase);
    }
}

impl Session<'_> {
    /// 正常启动只检查标记目录，避免为没有中断的会话扫描历史。
    pub(super) fn offer_recovery(&mut self) -> std::io::Result<bool> {
        let Some(root) = self.conversation.recorder.root() else {
            return Ok(false);
        };
        if !std::fs::read_dir(root.join(".pending")).is_ok_and(|mut it| it.next().is_some()) {
            return Ok(false);
        }
        let cwd = self.conversation.cwd.display().to_string();
        let mut rows = super::resume::list_sessions(Some(root), None);
        rows.retain_mut(|row| {
            if row.cwd != cwd {
                return false;
            }
            let Some(last) = phase(Some(root), &row.path) else {
                return false;
            };
            if SessionLease::occupied_by(&row.path).is_some() {
                return false;
            }
            row.preview = format!("[{}] {}", last.label(), row.preview);
            true
        });
        if rows.is_empty() {
            return Ok(false);
        }
        let (id, name) = super::resume::resolve_project_identity(&self.conversation.cwd);
        self.conversation
            .app
            .open_resume_picker_for_project(rows, cwd, id, name);
        self.screen.enter_overlay()?;
        self.draw_resume_picker()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_updates_survive_reopen_and_settle_independently() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let one = root.join("rollout-one.jsonl");
        let two = root.join("rollout-two.jsonl");
        assert_eq!(phase(Some(root), &one), None);
        record(root, &one, Some(Phase::Model)).unwrap();
        record(root, &two, Some(Phase::Tool)).unwrap();
        record(root, &one, Some(Phase::Approval)).unwrap();
        assert_eq!(phase(Some(root), &one), Some(Phase::Approval));
        record(root, &one, None).unwrap();
        assert_eq!(phase(Some(root), &one), None);
        assert_eq!(phase(Some(root), &two), Some(Phase::Tool));
    }
}

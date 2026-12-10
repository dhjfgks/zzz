//! 回合中途队列的**投递缝**：用户在一个回合还没跑完时提交的消息，先在这里等
//! 着，等那个回合走到下一轮开始时被折进它的上下文（`docs/input/queue.md`）。
//!
//! 只有这一个类型，主会话与子代理会话共用——这正是重点：两边的队列是**同一套**
//! 机制。事件循环推（[`SteerQueue::push`]），agent 循环自己的线程每轮开头取
//! （[`SteerQueue::take`]），位置就在上一轮工具结果之后——于是中途敲的消息能
//! **本回合内**到达模型，而不必等回合结束（的 steering；`run_agent` 里的
//! `pending_inputs`）。
//!
//! 它只装跨线程要过手的东西。用户**看见**的（输入框上方那几行 `❯ …`）是应用
//! 自己的镜像（`app::App::steered`、`agents::AgentRun::queued`）；投递事件
//! （`stream::StreamEvent::Steered`）在模型真的收到之后，才把它变成一条真的
//! 用户消息。

use std::sync::{Arc, Mutex};

/// 一条尚未投递的回合中途消息。`id` 由应用侧生成，是取消/召回时在共享队列
/// 里精确定位的凭据：只用文本会在重复消息上删错，只用位置会被后端并发的
/// `take` 抢走。
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct SteerEntry {
    pub id: u64,
    pub text: String,
}

/// 运行中回合的待投递消息。可克隆，而且每个克隆都是**同一个**队列（
/// `background::BackgroundRegistry` 那一套形状）。边界层留一份，每次构造后端都
/// 交出去一份克隆，所以 `/model` 或 `/settings` 改动之后接上的还是循环正在推的
/// 那个队列。
///
/// 锁中毒（某个工具线程 panic 了）按“队列为空”处理，而不是拖着界面一起崩：
/// 丢一条中途消息是可以补的——它还在应用的镜像里，会作为下一个回合发出去——而
/// 在这里 panic 不行。
#[derive(Clone, Default, Debug)]
pub struct SteerQueue {
    inner: Arc<Mutex<Vec<SteerEntry>>>,
}

impl SteerQueue {
    /// 空队列。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 交给运行中的回合一条消息——下一轮开头被读走。`id` 是应用侧生成的
    /// 稳定身份，`/queue` 的取消/召回靠它定位。
    pub fn push(&self, id: u64, text: &str) {
        if let Ok(mut pending) = self.inner.lock() {
            pending.push(SteerEntry {
                id,
                text: text.to_string(),
            });
        }
    }

    /// `id` 这条消息还在队列里吗？在就移走并返回它——取消与召回共用。
    /// `None` 表示后端已经 `take` 走了：模型已经读到，不能再撤。
    #[must_use]
    pub fn remove(&self, id: u64) -> Option<SteerEntry> {
        let mut pending = self.inner.lock().ok()?;
        let index = pending.iter().position(|entry| entry.id == id)?;
        Some(pending.remove(index))
    }

    /// 取走全部待投递消息，最早的在前——agent 循环每轮调一次。没有消息时返回
    /// 空表，这是常态，代价是一条无争用的锁。
    #[must_use]
    pub fn take(&self) -> Vec<SteerEntry> {
        match self.inner.lock() {
            Ok(mut pending) => std::mem::take(&mut *pending),
            Err(_) => Vec::new(),
        }
    }

    /// 取回**最新**那条还没投递的消息，供 Alt+Up 拉回输入框。轮次边界取走之后
    /// 就返回 `None`——模型已经拿到了，没有可改的了。
    #[must_use]
    pub fn take_last(&self) -> Option<SteerEntry> {
        self.inner.lock().ok()?.pop()
    }

    /// 清空全部待投递消息——`/queue` 的 `Ctrl+X`。已经 `take` 走的不受影响。
    pub fn clear(&self) {
        if let Ok(mut pending) = self.inner.lock() {
            pending.clear();
        }
    }

    /// 是不是没有待投递的消息。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self.inner.lock() {
            Ok(pending) => pending.is_empty(),
            Err(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_delivered_once() {
        let queue = SteerQueue::default();
        queue.push(1, "also check Manila");
        let taken = queue.take();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].text, "also check Manila");
        assert!(queue.take().is_empty(), "取走一次就空了");
    }

    #[test]
    fn delivery_keeps_the_submission_order() {
        let queue = SteerQueue::default();
        queue.push(1, "first");
        queue.push(2, "second");
        let taken = queue.take();
        let texts: Vec<&str> = taken.iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(texts, ["first", "second"], "轮次边界按最早的先读");
    }

    #[test]
    fn every_clone_is_the_same_queue() {
        let queue = SteerQueue::default();
        let handed_out = queue.clone();
        queue.push(7, "mid-turn note");
        let taken = handed_out.take();
        assert_eq!(taken[0].id, 7);
        assert_eq!(taken[0].text, "mid-turn note", "边界推、agent 线程取");
    }

    #[test]
    fn take_last_only_reclaims_an_undelivered_message() {
        let queue = SteerQueue::default();
        queue.push(1, "first");
        queue.push(2, "second");
        let last = queue.take_last().expect("the newest is still waiting");
        assert_eq!((last.id, last.text.as_str()), (2, "second"));
        let rest = queue.take();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].text, "first", "早的那条留着");
        assert_eq!(queue.take_last(), None, "再也没有可拉回的");
    }

    #[test]
    fn remove_targets_the_id_not_the_text() {
        let queue = SteerQueue::default();
        queue.push(10, "same");
        queue.push(11, "same");
        let removed = queue.remove(11).expect("the second duplicate is there");
        assert_eq!(removed.id, 11);
        let rest = queue.take();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].id, 10, "the first duplicate stays");
        assert_eq!(queue.remove(11), None, "a taken id cannot be removed twice");
    }

    #[test]
    fn clear_drops_only_what_the_loop_has_not_taken() {
        let queue = SteerQueue::default();
        queue.push(1, "first");
        queue.push(2, "second");
        let taken = queue.take();
        assert_eq!(taken.len(), 2);
        queue.push(3, "after the take");
        queue.clear();
        assert!(
            queue.is_empty(),
            "the taken entries are already the model's"
        );
    }

    #[test]
    fn emptiness_follows_the_pending_set() {
        let queue = SteerQueue::default();
        assert!(queue.is_empty());
        queue.push(1, "x");
        assert!(!queue.is_empty());
        let _ = queue.take();
        assert!(queue.is_empty());
    }
}

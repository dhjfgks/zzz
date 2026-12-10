//! `/queue`：逐条管理待处理的转向消息与后续回合消息。
//!
//! `Alt+Up` 只能召回**最后一条**；这个面板把两类积压按派发顺序列在一起，
//! 支持取消或召回任意一条（开头、中间、末尾）。它不替换 composer，而是把
//! 输入框上方的排队带变成管理列表；按键在面板打开期间由
//! [`App::on_key_queue_menu`] 独占（`docs/input/queue.md`）。
//!
//! 行是**每次现算、从不存储**的：数据就是 `App::steered` 与
//! `App::composer.queued`，所以后端取走一条、或一个后续回合被派发之后，
//! 列表不可能比真实队列多出或少掉一行。

use super::views::TOOL_VIEW_PAGE;
use super::*;

/// 一行指向的真实对象。转向消息用 id（共享队列与镜像的稳定身份）；后续回合
/// 用 `composer.queued` 里的位置——它只在应用侧，没有跨线程身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueTarget {
    /// 已交给运行中回合、模型尚未读到的一条消息。
    Steer { id: u64 },
    /// 无图片批次里的一条文本，可以单独取消/召回。
    Entry { batch: usize, text: usize },
    /// 一个不可拆的批次：带图片的 `Messages`，或一条 `Shell` 命令。
    Batch { batch: usize },
}

/// 管理列表的一行：目标、来源标签、正文与附件数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRow {
    pub target: QueueTarget,
    pub label: &'static str,
    pub text: String,
    pub images: usize,
}

/// 已打开的 `/queue` 面板状态（关闭时 [`App`] 上为 `None`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct QueueMenu {
    /// 高亮行在 [`App::queue_menu_rows`] 里的下标；行变化后读取时会被夹到
    /// 末尾，因此后端取走一条不会让下标悬空。
    pub selected: usize,
}

impl App {
    /// 打开 `/queue` 面板；先收起共用输入框的其他浮层，但保留 composer 的
    /// 草稿——关闭面板后还能接着写。
    pub fn open_queue_menu(&mut self) {
        self.shortcuts_open = false;
        self.command_menu = None;
        self.overlays.file_search = None;
        self.overlays.skill_picker = None;
        self.composer.backtrack = Backtrack::default();
        self.overlays.queue_menu = Some(QueueMenu::default());
    }

    /// 关闭面板；composer 原样回来。
    pub fn close_queue_menu(&mut self) {
        self.overlays.queue_menu = None;
    }

    /// 面板当前的行：转向消息在前（它们接下来会被读），后续回合在后
    /// （按派发顺序）。无图片批次逐条列出；带图片的批次与 shell 条目整批
    /// 一行——拆开会把附件和文本分开。
    #[must_use]
    pub fn queue_menu_rows(&self) -> Vec<QueueRow> {
        let mut rows = Vec::new();
        for entry in &self.steered {
            rows.push(QueueRow {
                target: QueueTarget::Steer { id: entry.id },
                label: zeroth_state::i18n::ui::queue_menu_this_turn(),
                text: entry.text.clone(),
                images: 0,
            });
        }
        for (batch, turn) in self.composer.queued.iter().enumerate() {
            match turn {
                QueuedTurn::Messages { texts, images } if images.is_empty() => {
                    for (text, body) in texts.iter().enumerate() {
                        rows.push(QueueRow {
                            target: QueueTarget::Entry { batch, text },
                            label: zeroth_state::i18n::ui::queue_menu_next_turn(),
                            text: body.clone(),
                            images: 0,
                        });
                    }
                }
                QueuedTurn::Messages { texts, images } => {
                    rows.push(QueueRow {
                        target: QueueTarget::Batch { batch },
                        label: zeroth_state::i18n::ui::queue_menu_next_turn(),
                        text: texts.join("\n"),
                        images: images.len(),
                    });
                }
                QueuedTurn::Shell(command) => rows.push(QueueRow {
                    target: QueueTarget::Batch { batch },
                    label: zeroth_state::i18n::ui::queue_menu_shell(),
                    text: format!("!{command}"),
                    images: 0,
                }),
            }
        }
        rows
    }

    /// 高亮行；列表变短时读取端夹到末尾。
    #[must_use]
    pub fn highlighted_queue_row(&self) -> Option<QueueRow> {
        let menu = self.overlays.queue_menu.as_ref()?;
        let rows = self.queue_menu_rows();
        rows.get(menu.selected.min(rows.len().saturating_sub(1)))
            .cloned()
    }

    /// 高亮行在完整列表里的实际下标（夹到有效范围）。
    fn queue_selection(&self) -> usize {
        let Some(menu) = self.overlays.queue_menu.as_ref() else {
            return 0;
        };
        menu.selected
            .min(self.queue_menu_rows().len().saturating_sub(1))
    }

    fn select_queue_row(&mut self, index: usize) {
        let len = self.queue_menu_rows().len();
        if let Some(menu) = self.overlays.queue_menu.as_mut() {
            menu.selected = index.min(len.saturating_sub(1));
        }
    }

    fn move_queue_selection(&mut self, delta: isize) {
        let selected = self.queue_selection() as isize;
        let len = self.queue_menu_rows().len() as isize;
        let next = (selected + delta).clamp(0, (len - 1).max(0));
        self.select_queue_row(next as usize);
    }

    /// 面板打开时的按键处理；面板独占按键，普通输入不会进入 composer。
    pub(super) fn on_key_queue_menu(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.close_queue_menu();
            return Action::None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('x') {
            return self.clear_queue_menu();
        }
        match key.code {
            KeyCode::Esc => {
                self.close_queue_menu();
                Action::None
            }
            KeyCode::Up => {
                self.move_queue_selection(-1);
                Action::None
            }
            KeyCode::Down => {
                self.move_queue_selection(1);
                Action::None
            }
            KeyCode::PageUp => {
                self.move_queue_selection(-(TOOL_VIEW_PAGE as isize));
                Action::None
            }
            KeyCode::PageDown => {
                self.move_queue_selection(TOOL_VIEW_PAGE as isize);
                Action::None
            }
            KeyCode::Home => {
                self.select_queue_row(0);
                Action::None
            }
            KeyCode::End => {
                let len = self.queue_menu_rows().len();
                self.select_queue_row(len.saturating_sub(1));
                Action::None
            }
            KeyCode::Enter => self.recall_selected_queue(),
            KeyCode::Char('x') | KeyCode::Delete => self.cancel_selected_queue(),
            _ => Action::None,
        }
    }

    /// 取消高亮行：后续回合直接改队列；转向消息把 id 交给边界（共享队列
    /// 只有那边能删）。
    fn cancel_selected_queue(&mut self) -> Action {
        let Some(row) = self.highlighted_queue_row() else {
            return Action::None;
        };
        match row.target {
            QueueTarget::Steer { id } => Action::CancelSteer { id },
            QueueTarget::Entry { batch, text } => {
                self.remove_queue_entry(batch, text);
                Action::None
            }
            QueueTarget::Batch { batch } => {
                self.remove_queue_batch(batch);
                Action::None
            }
        }
    }

    /// 召回高亮行到输入框并关闭面板；steer 由边界先从共享队列删掉再交回。
    fn recall_selected_queue(&mut self) -> Action {
        let Some(row) = self.highlighted_queue_row() else {
            return Action::None;
        };
        match row.target {
            QueueTarget::Steer { id } => {
                self.close_queue_menu();
                Action::RecallSteer { id }
            }
            QueueTarget::Entry { batch, text } => {
                let Some(QueuedTurn::Messages { texts, images }) =
                    self.composer.queued.get_mut(batch)
                else {
                    return Action::None;
                };
                if text >= texts.len() {
                    return Action::None;
                }
                let body = texts.remove(text);
                if texts.is_empty() && images.is_empty() {
                    self.composer.queued.remove(batch);
                }
                self.close_queue_menu();
                self.recall_input(&body);
                Action::None
            }
            QueueTarget::Batch { batch } => {
                if batch >= self.composer.queued.len() {
                    return Action::None;
                }
                let Some(turn) = self.composer.queued.remove(batch) else {
                    return Action::None;
                };
                self.close_queue_menu();
                match turn {
                    QueuedTurn::Messages { texts, images } => {
                        self.recall_input(&texts.join("\n"));
                        self.images = images;
                    }
                    QueuedTurn::Shell(command) => self.recall_input(&format!("!{command}")),
                }
                Action::None
            }
        }
    }

    /// `Ctrl+X`：清空全部后续回合与转向镜像；共享队列由边界按
    /// [`Action::ClearSteers`] 清。已经投递的 steer 不受影响——它们会作为
    /// 真实用户消息落地。
    fn clear_queue_menu(&mut self) -> Action {
        self.composer.queued.clear();
        self.steered.clear();
        if let Some(menu) = self.overlays.queue_menu.as_mut() {
            menu.selected = 0;
        }
        Action::ClearSteers
    }

    fn remove_queue_entry(&mut self, batch: usize, text: usize) {
        let Some(QueuedTurn::Messages { texts, images }) = self.composer.queued.get_mut(batch)
        else {
            return;
        };
        if text >= texts.len() {
            return;
        }
        texts.remove(text);
        if texts.is_empty() && images.is_empty() {
            self.composer.queued.remove(batch);
        }
        let selected = self.queue_selection();
        self.select_queue_row(selected);
    }

    fn remove_queue_batch(&mut self, batch: usize) {
        if batch >= self.composer.queued.len() {
            return;
        }
        self.composer.queued.remove(batch);
        let selected = self.queue_selection();
        self.select_queue_row(selected);
    }
}

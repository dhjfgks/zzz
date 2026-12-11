//! The subagent roster and its held notices: the live/retired runs and the
//! completion queues. Behaviour stays in `agent.rs` and `background.rs`.

use super::*;

/// One session's roster state.
#[derive(Debug, Default)]
pub struct RosterState {
    pub agents: Vec<AgentRun>,
    pub retired_agents: std::collections::VecDeque<AgentRun>,
    pub agents_generation: u64,
    pub pending_agents: std::collections::VecDeque<Held<AgentNotice>>,
    pub pending_bg: std::collections::VecDeque<Held<BgCompletion>>,
}

//! The states an agent is always in, and which of them collect data.

use serde::{Deserialize, Serialize};

/// Where an agent is in its life. The dashboard shows which.
///
/// In every state the agent sends a heartbeat, its version and capabilities,
/// its own health, and checks for updates. Without that the dashboard could
/// not tell "not started" from "broken".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Contacted the dashboard and is waiting for an admin to approve it.
    Pending,
    /// Approved. It has listed what it found and collects nothing yet.
    Discovered,
    /// An admin has chosen sensors and intervals.
    Configured,
    /// Collecting and sending.
    Running,
}

impl State {
    /// Only a running agent reads sensors.
    pub fn collects(self) -> bool {
        self == State::Running
    }

    /// Pausing returns a running agent to `Discovered`; nothing else changes.
    pub fn paused(self) -> State {
        match self {
            State::Running => State::Discovered,
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_running_agent_collects() {
        assert!(!State::Pending.collects());
        assert!(!State::Discovered.collects());
        assert!(!State::Configured.collects());
        assert!(State::Running.collects());
    }

    #[test]
    fn pausing_returns_to_discovered() {
        assert_eq!(State::Running.paused(), State::Discovered);
        assert_eq!(State::Pending.paused(), State::Pending);
        assert_eq!(State::Configured.paused(), State::Configured);
    }

    #[test]
    fn states_are_named_in_lowercase() {
        assert_eq!(
            serde_json::to_string(&State::Discovered).unwrap(),
            "\"discovered\""
        );
    }
}

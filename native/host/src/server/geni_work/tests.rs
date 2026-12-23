//! A whole host with a pretend model: it asks, reads, proposes and the review
//! changes what a person confirmed, once.
use super::question::Row;
use togle_session::{
    Provider,
    goals::{GoalSession, GoalState, GoalTarget},
};

/// A made-up agent session. Everything outside DESK is a paired computer.
pub(super) fn row(id: u64, title: &str, host: &str, state: GoalState) -> Row {
    Row {
        session: GoalSession {
            target: GoalTarget {
                host: (host != "DESK").then(|| host.to_lowercase()),
                session: id,
                version: "v".repeat(64),
            },
            title: title.into(),
            project: "Menu".into(),
            agent: Provider::Codex,
            state,
            review: None,
            can_send: false,
        },
        host: host.into(),
        project: "Menu".into(),
        marks: Default::default(),
        detail: None,
        updated_at: 0,
    }
}

//! Private review of one phone's access to the assistant on a paired VPS.
//! The only connection action is choosing an existing sign-in when the VPS
//! has no assistant configured. Profile IDs, paths and credentials stay there.
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub scope: String,
    pub recipient: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub review: String,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Connect { index: u8 },
    Allow {},
    Revoke {},
    ShareHistory {},
    HideHistory {},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Empty,
    Codex,
    Api,
    Unavailable,
}
impl Connection {
    pub fn connected(self) -> bool {
        matches!(self, Self::Codex | Self::Api)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Off,
    Ask,
    History,
}

pub const MAX_PROFILES: usize = 6;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub review: String,
    pub connection: Connection,
    pub access: Access,
    pub profiles: Vec<String>,
}

impl Review {
    pub fn valid(&self) -> bool {
        self.review.len() == 32
            && self.review.bytes().all(|c| c.is_ascii_hexdigit())
            && (self.profiles.is_empty()
                || (self.connection == Connection::Empty && self.access == Access::Off))
            && self.profiles.len() <= MAX_PROFILES
            && self.profiles.iter().enumerate().all(|(index, name)| {
                name.len() <= 64
                    && crate::AgentProfile::valid_shared_name(name)
                    && self.profiles[..index]
                        .iter()
                        .all(|other| other.to_lowercase() != name.to_lowercase())
            })
    }
    pub fn allows(&self, action: Action) -> bool {
        match action {
            Action::Connect { index } => {
                self.connection == Connection::Empty
                    && self.access == Access::Off
                    && (index as usize) < self.profiles.len()
            }
            Action::Allow {} => self.connection.connected() && self.access == Access::Off,
            Action::Revoke {} => self.access != Access::Off,
            Action::ShareHistory {} => self.connection.connected() && self.access == Access::Ask,
            Action::HideHistory {} => self.access == Access::History,
        }
    }
    pub fn confirmed(&self, action: Action, next: &Review) -> bool {
        if !self.valid() || !self.allows(action) || !next.valid() || self.review == next.review {
            return false;
        }
        let (connection, access) = match action {
            Action::Connect { .. } => (Connection::Codex, Access::Off),
            Action::Allow {} | Action::HideHistory {} => (self.connection, Access::Ask),
            Action::Revoke {} => (self.connection, Access::Off),
            Action::ShareHistory {} => (self.connection, Access::History),
        };
        (next.connection, next.access) == (connection, access)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn account_access_and_history_are_separate_decisions() {
        let mut before = Review {
            review: "a".repeat(32),
            connection: Connection::Empty,
            access: Access::Off,
            profiles: vec!["Work".into()],
        };
        assert!(before.valid());
        assert!(before.allows(Action::Connect { index: 0 }));
        assert!(!before.allows(Action::Connect { index: 1 }));
        assert!(!before.allows(Action::Allow {}));
        assert!(!before.allows(Action::ShareHistory {}));
        before.profiles.push("WORK".into());
        assert!(!before.valid());
        before.profiles = vec!["owner@example.test".into()];
        assert!(!before.valid());
        before.profiles.clear();
        before.connection = Connection::Codex;
        assert!(before.allows(Action::Allow {}));
        assert!(!before.allows(Action::ShareHistory {}));
        assert!(!before.allows(Action::Connect { index: 0 }));
        let mut next = Review {
            review: "b".repeat(32),
            access: Access::History,
            ..before.clone()
        };
        assert!(!before.confirmed(Action::Allow {}, &next));
        next.access = Access::Ask;
        assert!(before.confirmed(Action::Allow {}, &next));
        assert!(next.allows(Action::ShareHistory {}));
        next.connection = Connection::Unavailable;
        assert!(!next.allows(Action::ShareHistory {}));
        assert!(next.allows(Action::Revoke {}));
        assert!(!before.confirmed(Action::Allow {}, &next));
    }
    #[test]
    fn the_reviewer_cannot_supply_a_profile_command_or_permission() {
        for action in [
            json!({"kind":"connect","profile":"work"}),
            json!({"kind":"connect","index":0,"folder":"work"}),
            json!({"kind":"allow","history":true}),
            json!({"kind":"terminal"}),
            json!({"kind":"share_history","device":"other"}),
            json!({"kind":"revoke","command":"revoke"}),
        ] {
            assert!(serde_json::from_value::<Action>(action).is_err());
        }
    }
}

//! Ask Geni's chat model, independent of agent profiles and scheduled work.
//! The host supplies the choices and checks the revision again on save.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatModel {
    /// None means follow this connection's default.
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModelCommand {
    List {
        #[serde(default)]
        refresh: bool,
    },
    Choose {
        at: String,
        id: Option<String>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelView {
    pub at: String,
    pub selected: Option<String>,
    pub automatic: String,
    pub rows: Vec<ModelOption>,
    pub loading: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl ModelView {
    pub fn current(&self) -> &str {
        self.selected.as_deref().unwrap_or(&self.automatic)
    }
}

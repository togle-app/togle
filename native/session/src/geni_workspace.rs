//! Desktop and phone submit one user message. The selected host reconstructs the
//! conversation, checks access, selects the model and prepares any action.
use crate::{schedules::chat, skills::SkillRevision};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prompt {
    pub text: String,
    /// The client can review a new task with its other paired hosts.
    /// This hint grants no access and never applies to an existing job.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub choose_schedule_host: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillRevision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// The client can show sessions, reviews and pages with an answer. Only
    /// for a host that offers them: an older one refuses unknown fields.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub work: bool,
    /// The question belongs to the conversation about this item. Only for a
    /// host that keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<crate::geni_threads::Asked>,
}

/// A typed screen request, decided by the desktop and bound to that
/// question. The model cannot supply this value. Clients reveal controls
/// only while the requesting view, computer and grant are still current.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Page(commands::Page),
    Updates(String),
    Goal(String),
    Checks(Option<crate::checks::Frequency>),
    Preferences,
    Settings,
    Models,
    Skills,
    CreateSkill,
    Profiles,
    Service(crate::Service),
    ServerSetup,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Answer,
    Open(Target),
    Schedule,
    ChooseAgain,
    ReviewExpired,
}

/// Only the host can return verified controls. Model output is plain text.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Answer {
    pub text: String,
    pub control: Control,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<chat::Reply>,
}

pub mod commands;
mod destination;
pub use destination::HostPreference;
pub mod progress;

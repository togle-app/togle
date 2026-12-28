//! Read-only summaries from one authenticated host. The transport supplies
//! the host identity separately. A report cannot claim to be another device.
use crate::planner::{
    MeetingRequest,
    phone::{PhoneCalendars, PhoneMeeting},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Inbox,
    Meetings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "page", content = "data", rename_all = "snake_case")]
pub enum Report {
    Inbox(ProjectInbox),
    Meetings(ProjectCalendar),
}

impl Report {
    pub fn page(&self) -> Page {
        match self {
            Self::Inbox(_) => Page::Inbox,
            Self::Meetings(_) => Page::Meetings,
        }
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::Inbox(list) => list.valid(),
            Self::Meetings(list) => list.valid(),
        }
    }
    /// How the last check of every agent went.
    pub fn checks(&self) -> &[CheckStatus] {
        match self {
            Self::Inbox(list) => &list.checks,
            Self::Meetings(list) => &list.checks,
        }
    }
}

/// Presence and the authorized open count. This contains no message text.
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Status {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<usize>,
    #[serde(default)]
    pub calendar: bool,
}
impl Status {
    pub fn allows(&self, page: Page) -> bool {
        match page {
            Page::Inbox => self.inbox.is_some(),
            Page::Meetings => self.calendar,
        }
    }
}

/// The controls a computer exposes to this particular peer. The reverse
/// direction always comes from that peer's own authenticated response.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    pub inbox: bool,
    pub discussion: bool,
    pub calendar: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox_agents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_agents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_agents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_control: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_creation: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "operation", content = "data", rename_all = "snake_case")]
pub enum Request {
    List(Page),
    Inbox(crate::DeviceInboxRequest),
    Prepare(Preparation),
    Agent(crate::service_agents::Request),
    Schedule(crate::schedules::remote::Request),
}
impl Request {
    /// It only reads, so another connection may send it again.
    pub fn reads(&self) -> bool {
        match self {
            Self::List(_) => true,
            Self::Schedule(request) => request.reads(),
            _ => false,
        }
    }
    pub fn page(&self) -> Option<Page> {
        Some(match self {
            Self::Schedule(_) => return None,
            Self::List(page) => *page,
            Self::Agent(req) => crate::service_agents::page(req.service),
            Self::Inbox(_) => Page::Inbox,
            Self::Prepare(_) => Page::Meetings,
        })
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::List(_) => true,
            Self::Agent(req) => req.valid(),
            Self::Schedule(req) => req.valid(),
            Self::Prepare(review) => review.valid(),
            Self::Inbox(request) => {
                use crate::InboxCommand as Command;
                valid_access(&request.access, request.access.target.update.is_some())
                    && match &request.command {
                        // A task belongs to the computer that keeps it.
                        Command::CreateTask { .. } => false,
                        Command::Write { text, .. } => {
                            text.chars().count() <= crate::REPLY_LIMIT && !text.contains('\0')
                        }
                        _ => true,
                    }
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "operation", content = "data", rename_all = "snake_case")]
pub enum Response {
    List {
        report: Option<Report>,
        #[serde(default)]
        preparation: bool,
    },
    Inbox(crate::DeviceInboxResult),
    Prepare(crate::DeviceMeetingResult),
    Agent(crate::service_agents::Response),
    Schedule(crate::schedules::remote::Response),
}

fn valid_access(access: &crate::InboxAccess, update: bool) -> bool {
    let target = &access.target;
    !access.grant.is_empty()
        && access.grant.len() <= 256
        && !access.grant.chars().any(char::is_control)
        && target.job != 0
        && target.version != 0
        && target.update.is_some() == update
        && target
            .update
            .is_none_or(|u| u.job == target.job && u.index < 40)
}

mod checks;
pub use checks::CheckStatus;

impl ProjectInbox {
    pub fn valid(&self) -> bool {
        checks::valid(&self.checks, Page::Inbox)
            && self.items.len() <= 40
            && self.agents.len() <= 40
            && self
                .agents
                .iter()
                .all(|a| a.source.len() <= 1024 && valid_access(&a.access, false))
            && self.items.iter().all(|item| {
                let words = [&item.sender, &item.channel, &item.due, &item.reply];
                item.title.len() <= 2000
                    && item.source.len() <= 1024
                    && item.next.len() <= 3000
                    && item.meeting.as_ref().is_none_or(|one| {
                        one.id.len() <= 64
                            && one.agenda.len() <= 8000
                            && one.guests.len() <= 50
                            && one.guests.iter().all(|guest| guest.len() <= 320)
                    })
                    && item.id.as_ref().is_none_or(|id| {
                        id.len() <= 128 && !id.is_empty() && !id.chars().any(char::is_control)
                    })
                    && words.iter().all(|text| {
                        let text = text.as_deref().unwrap_or_default();
                        text.len() <= 1024 && !text.chars().any(char::is_control)
                    })
                    && item
                        .access
                        .as_ref()
                        .is_none_or(|access| valid_access(access, true))
            })
    }
}
impl ProjectCalendar {
    pub fn valid(&self) -> bool {
        checks::valid(&self.checks, Page::Meetings)
            && self.items.len() <= 40
            && self.today.len() <= 32
            && self.timezone.len() <= 128
            && self.planner.as_ref().is_none_or(PhoneCalendars::valid)
            && self.items.iter().all(|e| {
                e.title.len() <= 2000
                    && e.source.len() <= 1024
                    && e.when.len() <= 512
                    && e.time.len() <= 128
                    && e.day.len() <= 32
                    && e.preparation.as_ref().is_none_or(|p| p.len() <= 8000)
                    && e.key.as_ref().is_none_or(|value| {
                        value.len() <= 128
                            && !value.is_empty()
                            && !value.chars().any(char::is_control)
                    })
                    && e.calendar != Some(0)
                    && e.change.as_ref().is_none_or(PhoneMeeting::valid)
                    && e.prepare.as_ref().is_none_or(|p| p.meeting != 0)
            })
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectInbox {
    #[serde(default)]
    pub checks: Vec<CheckStatus>,
    pub items: Vec<ProjectInboxItem>,
    #[serde(default)]
    pub agents: Vec<ProjectInboxAgent>,
    /// This computer keeps notes with a letter, such as a later time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectInboxAgent {
    pub source: String,
    pub access: crate::InboxAccess,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectInboxItem {
    /// The same in every report while its service names the thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub checked_at: Option<i64>,
    #[serde(default)]
    pub access: Option<crate::InboxAccess>,
    #[serde(default)]
    pub handled: bool,
    /// Someone made a task of it on its computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed: Option<i64>,
    /// How a reply that nobody sent starts. Only for a device that may open
    /// the letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    pub title: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub next: String,
    pub urgent: bool,
    /// The meeting that the message asks for, for a phone that may invite.
    /// Another phone that may open the message only gets its `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<MeetingRequest>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct ProjectCalendar {
    #[serde(default)]
    pub checks: Vec<CheckStatus>,
    pub items: Vec<ProjectEvent>,
    #[serde(default)]
    pub today: String,
    #[serde(default)]
    pub timezone: String,
    /// Where this phone may add meetings, when it was allowed to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planner: Option<PhoneCalendars>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectEvent {
    /// Opaque event identity. No provider URL or invitation leaves the host.
    #[serde(default)]
    pub key: Option<String>,
    pub title: String,
    pub source: String,
    pub when: String,
    #[serde(default)]
    pub calendar: Option<u64>,
    #[serde(default)]
    pub start: Option<i64>,
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub minutes: Option<u64>,
    #[serde(default)]
    pub preparation: Option<String>,
    #[serde(default)]
    pub prepare: Option<ProjectPrepare>,
    /// How this phone may change it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<PhoneMeeting>,
    /// Its computer listens to it now. Nothing that anyone says leaves there.
    #[serde(default)]
    pub live: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectPrepare {
    pub meeting: u64,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub grant: Option<String>,
    pub working: bool,
    #[serde(default)]
    pub ready_for_review: bool,
    #[serde(default)]
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preparation {
    pub meeting: u64,
    pub version: u64,
    pub grant: String,
}

impl ProjectPrepare {
    pub fn target(&self) -> Option<Preparation> {
        let target = Preparation {
            meeting: self.meeting,
            version: self.version,
            grant: self.grant.clone()?,
        };
        target.valid().then_some(target)
    }
}

impl Preparation {
    pub fn valid(&self) -> bool {
        self.meeting != 0
            && self.version != 0
            && self.grant.len() == 32
            && self.grant.bytes().all(|b| b.is_ascii_hexdigit())
    }

    pub fn request(&self) -> serde_json::Value {
        serde_json::json!({"operation":"prepare","meeting":self.meeting, "version":self.version,"grant":self.grant})
    }
}

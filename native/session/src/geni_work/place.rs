//! Named places in Togle. An answer or an alert can lead to one of them. The
//! client decides which control that is.
use crate::goals::GoalTarget;
use serde::{Deserialize, Serialize};

/// Words that a new form can start with.
pub const DRAFT_LIMIT: usize = 160;

macro_rules! places {
    ($($name:ident $key:literal $label:literal $where:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Place {
            $($name,)+
            /// A place that only a newer Togle knows.
            #[serde(other)]
            Unknown,
        }

        impl Place {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];

            /// The name that a model uses.
            pub const fn key(self) -> &'static str {
                match self {
                    $(Self::$name => $key,)+
                    Self::Unknown => "unknown",
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$name => $label,)+
                    Self::Unknown => "Togle",
                }
            }

            /// Setup that belongs to the computer in front of a person.
            pub const fn desktop_only(self) -> bool {
                match self {
                    $(Self::$name => places!(@$where),)+
                    Self::Unknown => true,
                }
            }
        }
    };
    (@desktop) => { true };
    (@anywhere) => { false };
}

places! {
    Connections "connections" "AI connections" desktop,
    AgentSettings "agent_settings" "Agent settings" desktop,
    Devices "devices" "Devices" desktop,
    Keys "keys" "Keyboard shortcuts" desktop,
    Speech "speech" "Speech recognition" desktop,
    Dictation "dictation" "Voice typing" desktop,
    Appearance "appearance" "Appearance" desktop,
    AppUpdates "app_updates" "App updates" desktop,
    MeetingSettings "meeting_settings" "Meeting settings" desktop,
    Recordings "recordings" "Meeting recordings" desktop,
    AddClaude "add_claude" "Add Claude Code" desktop,
    AddCodex "add_codex" "Add Codex" desktop,
    ExistingProfile "existing_profile" "Use a CLI configuration folder" desktop,
    NewWorkspace "new_workspace" "New workspace" desktop,
    Preferences "preferences" "Togle settings" anywhere,
    Todo "todo" "Tasks" anywhere,
    Agents "agents" "Agents" anywhere,
    Inbox "inbox" "Inbox" anywhere,
    Meetings "meetings" "Meetings" anywhere,
    Usage "usage" "Usage" anywhere,
    Calls "calls" "Scheduled jobs" anywhere,
    Checks "checks" "To-do checks" anywhere,
    Accounts "accounts" "Agent accounts" anywhere,
    Models "models" "Chat model" anywhere,
    Activity "activity" "Activity" anywhere,
    Decisions "decisions" "Decisions" anywhere,
    Updates "updates" "Agent updates" anywhere,
    Settings "settings" "Assistant settings" anywhere,
    Skills "skills" "My skills" anywhere,
    Spaces "spaces" "Workspaces" anywhere,
    Calendars "calendars" "Calendars" anywhere,
    Workers "workers" "Worker access" anywhere,
    Memory "memory" "Memory" anywhere,
    Sessions "sessions" "Agent sessions" anywhere,
    NewJob "new_job" "Schedule a job" anywhere,
    NewMeeting "new_meeting" "Schedule a meeting" anywhere,
    NewTodo "new_todo" "Add a to-do" anywhere,
    NewSkill "new_skill" "Create a skill" anywhere,
    Goal "goal" "Goal" anywhere,
    EmailSetup "email_setup" "Email setup" anywhere,
    SlackSetup "slack_setup" "Slack setup" anywhere,
    JiraSetup "jira_setup" "Jira setup" anywhere,
    GithubSetup "github_setup" "GitHub setup" anywhere,
    CalendarSetup "calendar_setup" "Calendar setup" anywhere,
    ServerSetup "server_setup" "VPS setup" anywhere,
}

impl Place {
    pub fn named(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|place| place.key() == key)
    }

    /// Its form can start with words from the conversation.
    pub const fn takes_draft(self) -> bool {
        matches!(
            self,
            Self::NewJob | Self::NewMeeting | Self::NewTodo | Self::NewSkill | Self::Goal
        )
    }
}

/// Where an answer leads. Nothing on that page is submitted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Show {
    Open {
        place: Place,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draft: Option<String>,
    },
    Session {
        target: GoalTarget,
    },
    /// A meeting of the computer that answered.
    Meeting {
        id: u64,
    },
    Review {
        ticket: String,
    },
    Back,
    #[serde(other)]
    Unknown,
}

impl Show {
    pub fn open(place: Place) -> Self {
        Self::Open { place, draft: None }
    }

    /// A model writes the draft, so only one short line of plain text passes.
    pub fn drafted(place: Place, draft: &str) -> Option<Self> {
        let draft = draft.trim();
        (place.takes_draft()
            && !draft.is_empty()
            && draft.chars().count() <= DRAFT_LIMIT
            && !draft.chars().any(char::is_control))
        .then(|| Self::Open {
            place,
            draft: Some(draft.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_has_one_name_that_reads_back() {
        for place in Place::ALL {
            let name = serde_json::to_value(place).unwrap();
            assert_eq!(name, place.key(), "{place:?}");
            assert_eq!(Place::named(place.key()), Some(*place));
            assert!(!place.label().is_empty());
        }
        assert_eq!(
            serde_json::from_value::<Place>(serde_json::json!("roof")).unwrap(),
            Place::Unknown
        );
        assert_eq!(Place::named("unknown"), None);
    }

    #[test]
    fn only_new_forms_take_one_short_line() {
        let draft = Show::drafted(Place::NewTodo, " Check the export ").unwrap();
        assert_eq!(
            serde_json::to_value(&draft).unwrap(),
            serde_json::json!({"action":"open","place":"new_todo","draft":"Check the export"})
        );
        assert!(Show::drafted(Place::Agents, "Check").is_none());
        assert!(Show::drafted(Place::NewTodo, "two\nlines").is_none());
        assert!(Show::drafted(Place::NewTodo, &"a".repeat(161)).is_none());
        let later = serde_json::json!({"action":"fold","depth":2});
        assert_eq!(
            serde_json::from_value::<Show>(later).unwrap(),
            Show::Unknown
        );
    }
}

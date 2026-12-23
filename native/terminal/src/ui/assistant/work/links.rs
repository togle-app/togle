//! Resolve only named destinations. A model suggestion is inert until the
//! person taps the corresponding link. Never reinterpret answer prose.
use super::{Page, Place, Show, Work};
use togle_session::{
    Service,
    geni_workspace::{Target, commands::Page as Tab},
};

impl Work {
    /// A session named by a model or an activity item is read first. Only a
    /// second explicit tap can open its terminal.
    pub fn follow(&mut self, link: &Show) -> bool {
        if !self.available() || self.writing() {
            return false;
        }
        let page = match link {
            Show::Open {
                place: Place::Decisions,
                ..
            } => Page::Decisions,
            Show::Open {
                place: Place::Activity,
                ..
            } => Page::Activity,
            Show::Open {
                place: Place::Sessions,
                ..
            } => Page::Sessions {
                search: String::new(),
            },
            Show::Session { target } => Page::Session {
                target: target.clone(),
                detail: None,
            },
            Show::Back => {
                self.back();
                return true;
            }
            _ => return false,
        };
        self.push(page);
        true
    }
}

/// Pages outside this view use the ordinary desktop or phone routing, which
/// checks the current host, grant and any unsaved drafts before navigation.
pub fn destination(link: &Show) -> Option<(Target, String)> {
    if matches!(link, Show::Meeting { .. }) {
        return Some((Target::Page(Tab::Meetings), String::new()));
    }
    let Show::Open { place, draft } = link else {
        return None;
    };
    let draft = draft
        .as_deref()
        .filter(|value| Show::drafted(*place, value).is_some())
        .unwrap_or_default();
    let mut request = String::new();
    let target = match place {
        Place::Agents => Target::Page(Tab::Agents),
        Place::Todo | Place::NewTodo => Target::Page(Tab::Tasks),
        Place::Inbox => Target::Page(Tab::Inbox),
        Place::Meetings | Place::NewMeeting => Target::Page(Tab::Meetings),
        Place::Calls => Target::Page(Tab::Scheduled),
        Place::NewJob => {
            request = format!("/schedule-agent {draft}");
            Target::Page(Tab::ScheduleTask(draft.trim().into()))
        }
        Place::Goal => Target::Goal(draft.into()),
        Place::Updates => Target::Updates(String::new()),
        Place::Checks => Target::Checks(None),
        Place::Settings => Target::Settings,
        Place::Memory => Target::Preferences,
        Place::Models => Target::Models,
        Place::Skills => Target::Skills,
        Place::NewSkill => Target::CreateSkill,
        Place::Accounts | Place::ExistingProfile | Place::AddClaude | Place::AddCodex => {
            Target::Profiles
        }
        Place::EmailSetup => {
            request = "/email-agent".into();
            Target::Service(Service::Email)
        }
        Place::SlackSetup => {
            request = "/slack-agent".into();
            Target::Service(Service::Slack)
        }
        Place::GithubSetup => {
            request = "/github-agent".into();
            Target::Service(Service::Github)
        }
        Place::JiraSetup => {
            request = "/jira-agent".into();
            Target::Service(Service::Jira)
        }
        Place::CalendarSetup | Place::Calendars => {
            request = "/calendar".into();
            Target::Service(Service::Calendar)
        }
        Place::ServerSetup => {
            request = "/setup-vps".into();
            Target::ServerSetup
        }
        _ => return None,
    };
    Some((target, request))
}

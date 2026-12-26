//! Central routing for questions asked in any desktop window or paired
//! phone. The caller supplies only a new message and optional references.
use super::{Actor, Confirm, Host, LIFETIME, Pending, Step};
use crate::geni::workspace::{Purpose, Question};
use togle_session::{
    asks::{WorkIntent, work_intent},
    geni_workspace::{
        Target,
        commands::{self, Page, PreferenceRequest},
        progress::updates_command,
    },
    schedules::chat::{self, Request},
};

fn purpose(message: &str) -> Option<Purpose> {
    let clean = message
        .trim()
        .trim_end_matches('?')
        .trim_end()
        .to_ascii_lowercase();
    let target = match clean.as_str() {
        "/activity"
        | "show activity"
        | "who is working"
        | "who's working"
        | "what are you doing"
        | "what are you doing right now" => return Some(Purpose::Activity),
        "/model" | "which model are you using" | "what model are you using" => {
            return Some(Purpose::Model);
        }
        "who are you" | "what can you do" => return Some(Purpose::Identity),
        "/" | "/help" => return Some(Purpose::Help),
        "/models" => Target::Models,
        "/skills" => Target::Skills,
        "/create" => Target::CreateSkill,
        "/connect-profile" => Target::Profiles,
        _ if commands::vps_setup(message) => Target::ServerSetup,
        _ => {
            if let Some(service) = commands::service_setup(message) {
                Target::Service(service)
            } else if let Some(filter) = updates_command(message) {
                Target::Updates(filter.into())
            } else if let Some(title) = commands::goal_command(message) {
                Target::Goal(title.into())
            } else if let Some(interval) = commands::checks_command(message) {
                Target::Checks(interval)
            } else if work_intent(message) == Some(WorkIntent::All { personal: false }) {
                Target::Checks(None)
            } else if let Some(request) = commands::preference(message) {
                match request {
                    PreferenceRequest::Settings => Target::Settings,
                    _ => Target::Preferences,
                }
            } else {
                Target::Page(Page::requested(message)?)
            }
        }
    };
    Some(Purpose::Open(target))
}

fn confirms(action: Confirm, input: &str) -> bool {
    matches!(input, "confirm" | "yes" | "go ahead")
        || match action {
            Confirm::Schedule => matches!(input, "schedule" | "schedule it"),
            Confirm::Change => matches!(input, "save changes" | "change it"),
            Confirm::Remove => matches!(input, "remove" | "remove it"),
        }
}

fn schedule_input(
    holds: &Pending,
    actor: &Actor,
    text: &str,
    ticket: Option<&str>,
) -> Option<Purpose> {
    if let Some(ticket) = ticket {
        let message = chat::normalized(text.trim_end_matches(['.', '!', '?']));
        if matches!(
            message.as_str(),
            "cancel" | "no" | "never mind" | "nevermind" | "stop"
        ) {
            return Some(Purpose::Schedule(Request::Cancel {
                ticket: ticket.into(),
            }));
        }
        if let Some(hold) = holds
            .0
            .get(actor)
            .filter(|h| h.ticket == ticket && h.since.elapsed() < LIFETIME)
        {
            match &hold.step {
                Step::Review(row) if confirms(row.action, &message) => {
                    return Some(Purpose::Schedule(Request::Confirm {
                        ticket: ticket.into(),
                    }));
                }
                Step::Choose(workers) => {
                    let number = message.parse::<usize>().ok();
                    let matches: Vec<_> = workers
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| {
                            w.name
                                .split(" · ")
                                .any(|part| chat::normalized(part) == message)
                                || chat::normalized(&w.name) == message
                        })
                        .map(|(i, _)| i)
                        .collect();
                    let index = number
                        .and_then(|n| n.checked_sub(1))
                        .filter(|&i| i < workers.len())
                        .or(match matches.as_slice() {
                            [n] => Some(*n),
                            _ => None,
                        });
                    if let Some(index) = index {
                        return Some(Purpose::Schedule(Request::Choose {
                            ticket: ticket.into(),
                            index,
                        }));
                    }
                    if number.is_some() || !matches.is_empty() {
                        return Some(Purpose::ChooseAgain);
                    }
                }
                _ => {}
            }
        } else if message.parse::<usize>().is_ok()
            || [Confirm::Schedule, Confirm::Remove, Confirm::Change]
                .into_iter()
                .any(|c| confirms(c, &message))
        {
            return Some(Purpose::ReviewExpired);
        }
    }
    // A service connection has a restricted review. Never translate its
    // instructions into an ordinary scheduled prompt.
    if commands::service_setup(text).is_some() {
        return None;
    }
    chat::parse(text).map(|_| {
        Purpose::Schedule(Request::Propose {
            text: text.to_owned(),
        })
    })
}

impl Host {
    pub(in crate::server) fn desktop_purpose(
        &self,
        client: u64,
        prompt: &togle_session::geni_workspace::Prompt,
    ) -> Option<Question> {
        self.schedule_reviews
            .classify(&Actor::Desktop(client), prompt)
    }
    #[cfg(feature = "reach-setup")]
    pub(in crate::server) fn phone_purpose(
        &self,
        device: &str,
        prompt: &togle_session::geni_workspace::Prompt,
    ) -> Option<Question> {
        self.schedule_reviews
            .classify(&Actor::Phone(device.to_owned()), prompt)
    }
}
impl Pending {
    fn classify(
        &self,
        actor: &Actor,
        prompt: &togle_session::geni_workspace::Prompt,
    ) -> Option<Question> {
        let text = prompt.text.trim();
        // An explicit destination is part of a new, uncommitted review.
        // Never strip it and accidentally issue a local schedule approval.
        if chat::targeted_task(text).is_some() {
            return (prompt.choose_schedule_host && prompt.skill.is_none()).then(|| Question {
                text: text.to_owned(),
                purpose: Purpose::Open(Target::Page(Page::ScheduleTask(text.to_owned()))),
            });
        }
        let purpose = schedule_input(self, actor, text, prompt.review.as_deref())
            .or_else(|| purpose(text))?;
        // A group review is an ordinary AI turn and a client-side page.
        // Do not also issue an approval for a local job on the Geni host.
        let purpose = if prompt.choose_schedule_host
            && prompt.skill.is_none()
            && matches!(purpose, Purpose::Schedule(Request::Propose { .. }))
            && chat::new_task(text).is_some()
        {
            Purpose::Open(Target::Page(Page::ScheduleTask(text.to_owned())))
        } else {
            purpose
        };
        Some(Question {
            text: text.to_owned(),
            purpose,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Service, geni_workspace::Prompt};
    #[test]
    fn group_selection_can_only_open_an_unassigned_new_task() {
        let pending = Pending::default();
        let route = |text: &str, choose: bool| {
            let prompt = Prompt {
                work: false,
                text: text.into(),
                choose_schedule_host: choose,
                history: None,
                review: None,
                skill: None,
                thread: None,
            };
            pending
                .classify(&Actor::Desktop(9), &prompt)
                .map(|q| q.purpose)
        };
        for text in [
            "Review open builds every weekday at 9 am on VEGA",
            "Review open builds every weekday at 9 am on this computer",
            "Review open builds every weekday at 9 am on my VPS",
        ] {
            let page = Page::ScheduleTask(text.to_owned());
            assert!(page.matches_schedule(text));
            assert!(
                !page
                    .matches_schedule("Review open builds every weekday at 9 am on another device")
            );
            assert_eq!(route(text, true), Some(Purpose::Open(Target::Page(page))));
            assert_eq!(route(text, false), None);
        }
        let text = "Review open builds every weekday at 9 am";
        assert_eq!(
            route(text, true),
            Some(Purpose::Open(Target::Page(Page::ScheduleTask(text.into()))))
        );
        assert!(matches!(
            route(text, false),
            Some(Purpose::Schedule(Request::Propose { .. }))
        ));
        let named = "Ask Codex to review builds daily at 10 AM";
        assert_eq!(
            route(named, true),
            Some(Purpose::Open(Target::Page(Page::ScheduleTask(
                named.into()
            ))))
        );
        assert!(matches!(
            route(named, false),
            Some(Purpose::Schedule(Request::Propose { .. }))
        ));
        assert_eq!(
            route("Set up my Inbox", true),
            route("Set up my Inbox", false)
        );
        for edit in [
            "move Review open builds to 10 am",
            "remove Review open builds",
            "Schedule it",
            "yes",
        ] {
            assert_eq!(route(edit, true), route(edit, false));
        }
        let page = Page::ScheduleTask(text.into());
        assert!(page.matches_schedule(text));
        assert!(!page.matches_schedule("Check a different project daily at 9 am"));
        assert!(!page.matches_schedule("/schedule-agent Work"));
    }
    #[test]
    fn phone_and_desktop_use_the_same_authority_and_never_parse_answers() {
        let reviews = Pending::default();
        let desktop = Actor::Desktop(3);
        for text in [
            "/model",
            "/help",
            "Who are you?",
            "what are you doing?",
            "Show Inbox",
            "/agents",
            "/activity",
            "/memory",
            "/remember secret",
            "/updates",
            "my goal is QA",
            "check my to-dos hourly",
            "/models",
            "/skills",
            "/schedule-agent QA",
            "Review storefront changes every weekday at 9 AM",
        ] {
            let prompt = Prompt {
                work: false,
                text: text.into(),
                choose_schedule_host: false,
                history: None,
                review: None,
                skill: None,
                thread: None,
            };
            let request = reviews
                .classify(&desktop, &prompt)
                .unwrap_or_else(|| panic!("Missing {text}"));
            assert_eq!(request.text, text);
            #[cfg(feature = "reach-setup")]
            assert_eq!(
                reviews
                    .classify(&Actor::Phone("peer".into()), &prompt)
                    .unwrap()
                    .purpose,
                request.purpose
            );
        }
        for (text, target) in [
            ("/models", Target::Models),
            ("  /MODELS  ", Target::Models),
            ("Show Inbox", Target::Page(Page::Inbox)),
            ("/goal Check pricing", Target::Goal("Check pricing".into())),
            (
                "/schedule-agent Run reports",
                Target::Page(Page::ScheduleTask("Run reports".into())),
            ),
            ("/remember keep this private", Target::Preferences),
            ("/checks", Target::Checks(None)),
            ("Take care of my work tasks", Target::Checks(None)),
            ("/calendar", Target::Service(Service::Calendar)),
            ("/github-agent", Target::Service(Service::Github)),
            (
                "Manage my GitHub checks on VEGA",
                Target::Service(Service::Github),
            ),
            ("/setup-vps", Target::ServerSetup),
            (
                "Check my email every weekday",
                Target::Service(Service::Email),
            ),
            ("Set up a meeting agent", Target::Service(Service::Calendar)),
        ] {
            assert_eq!(purpose(text), Some(Purpose::Open(target)));
        }
        for prompt in ["/model", "Use /models", "/models arbitrary"] {
            assert_ne!(purpose(prompt), Some(Purpose::Open(Target::Models)));
        }
        assert!(
            schedule_input(
                &reviews,
                &desktop,
                "Check my email every weekday at 9 AM",
                None
            )
            .is_none()
        );
        assert!(schedule_input(&reviews, &desktop, "yes", None).is_none());
        assert!(matches!(
            schedule_input(&reviews, &desktop, "yes", Some("old")),
            Some(Purpose::ReviewExpired)
        ));
        assert!(matches!(
            purpose("Who is working?"),
            Some(Purpose::Activity)
        ));
    }
}

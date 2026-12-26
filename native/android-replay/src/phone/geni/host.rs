//! The computers that can answer. The page always says which one does.
use super::{
    Panel, Reply,
    page::{Act, act},
};
use crate::phone::agents::Agents;
use togle_native_terminal::{
    pages::geni::{Ask, Host, Unsent, asked, hosts, unsent},
    theme::Palette,
    view::{Look, col, para, row},
};

pub(super) enum Availability {
    Denied,
    Offline,
    NoConnection,
    Ready,
}

impl Availability {
    pub(super) fn from_reply(reply: Reply) -> Self {
        match reply {
            Reply::Ready { .. } => Self::Ready,
            Reply::Denied => Self::Denied,
            Reply::NoConnection => Self::NoConnection,
            _ => Self::Offline,
        }
    }

    pub(super) fn allowed(&self) -> bool {
        matches!(self, Self::Ready | Self::NoConnection)
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Denied => "Phone access is off",
            Self::Offline => "Offline or unavailable",
            Self::NoConnection => "Needs an AI account",
            Self::Ready => "Available",
        }
    }

    pub(super) fn guidance(&self, server: bool) -> Option<&'static str> {
        use Availability::*;
        match (self, server) {
            (Ready | Offline, _) => None,
            (Denied, false) => Some(
                "On that computer, open Devices & access in Settings. Choose this phone and turn on Allow Geni on phone.",
            ),
            (NoConnection, false) => Some(
                "In Settings on that computer, choose a signed-in profile or API model for Geni.",
            ),
            (Denied | NoConnection, true) if crate::phone::device_channel() == "dev" => Some(
                "On the managing desktop, open Share a VPS project. Select this phone, then Ask Geni on this VPS to review the connection and phone access.",
            ),
            (Denied, true) => {
                Some("Ask the person managing this VPS to review Geni access for this phone.")
            }
            (NoConnection, true) => Some(
                "The VPS needs its own AI connection. Check the selected account on the server.",
            ),
        }
    }
}

impl Panel {
    /// The chosen computer, while it is still in the group.
    pub(super) fn selected(&self) -> Option<(String, String)> {
        let chosen = self.chosen.as_ref()?;
        self.hosts.iter().find(|(id, _)| id == chosen).cloned()
    }

    pub(super) fn status_of_chosen(&self) -> Option<&Availability> {
        self.status.get(self.chosen.as_ref()?)
    }

    /// What the page says before a computer is chosen, and whether one could
    /// answer.
    pub(super) fn nobody(&self) -> (&'static str, bool) {
        let some = |test: fn(&Availability) -> bool| self.status.values().any(test);
        if self.hosts.is_empty() {
            ("No computer connected", false)
        } else if some(Availability::allowed) {
            ("Choose a computer", true)
        } else if some(|status| matches!(status, Availability::Denied)) {
            ("Access needed", true)
        } else if self.status.len() < self.hosts.len() {
            ("Checking access", false)
        } else {
            ("Offline", false)
        }
    }

    /// The list to choose from, while nobody chose a computer. `written` says
    /// that a draft waits in the box.
    pub(super) fn chooser<'a>(
        &self,
        p: &'static Palette,
        agents: &Agents,
        working: bool,
        written: bool,
    ) -> Ask<'a, Act> {
        let some = |test: fn(&Availability) -> bool| self.status.values().any(test);
        let denied = some(|access| matches!(access, Availability::Denied));
        let title = match denied && !some(Availability::allowed) {
            true => "Allow this phone to use Geni",
            false => "Choose where Geni runs",
        };
        let free = !working || self.flight == super::Flight::Refresh;
        let rows = self.hosts.iter().enumerate().map(|(at, (id, name))| {
            let status = self.status.get(id);
            let detail = status.map_or("Checking access", Availability::label);
            Host {
                name: name.clone(),
                server: agents.is_server(id),
                detail: detail.to_owned(),
                ready: free && status.is_some_and(Availability::allowed),
                press: Act::Computer(at),
            }
        });
        let mut help = Vec::new();
        for (device, status) in &self.status {
            if let Some(words) = status.guidance(agents.is_server(device))
                && !help.contains(&words)
            {
                help.push(words);
            }
        }
        let again = act(p, Look::Outline, "Check again", Act::Again).disabled(working);
        let draft = match () {
            () if self.draft.needs_review() => {
                Some(self.unsent(p, Some("Reconnect to use this draft.")))
            }
            () if written => Some(Ask {
                title: "Unsent draft".to_owned(),
                words: vec!["Your draft is still on this phone.".to_owned()],
                warning: None,
                own: None,
                buttons: vec![act(p, Look::Text, "Discard draft", Act::Discard)],
                wide: None,
            }),
            () => None,
        };
        let draft = draft.map(|draft| asked(p, draft).pad((15., 0., 0., 0.)).border_t(1., p.line));
        Ask {
            title: title.to_owned(),
            words: vec![
                "Questions and actions go to the selected computer or VPS. Pages you open appear here on your phone."
                    .to_owned(),
            ],
            warning: self.error.clone(),
            own: Some(
                col()
                    .gap(15.)
                    .kid(hosts(p, rows.collect()))
                    .kids(help.into_iter().map(para))
                    .kid(row().kid(again))
                    .maybe(draft),
            ),
            buttons: Vec::new(),
            wide: None,
        }
    }

    /// The draft from before the access changed. `stuck` says why nobody can
    /// go on with it now.
    pub(super) fn unsent<'a>(&self, p: &'static Palette, stuck: Option<&str>) -> Ask<'a, Act> {
        let text = self.draft.previous().and_then(|draft| draft.text);
        let draft = Unsent {
            text: text.map(str::to_owned),
            stuck: stuck.map(str::to_owned),
            review: Act::Review,
            take: Act::Take,
            discard: Act::Discard,
        };
        Ask {
            warning: self.error.clone().filter(|_| stuck.is_none()),
            ..unsent(p, draft)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::conversation::Decision, *};

    #[test]
    fn the_heading_says_why_no_computer_answers_yet() {
        let mut panel = Panel::default();
        let says = |panel: &Panel| panel.nobody().0;
        assert_eq!(says(&panel), "No computer connected");
        panel.hosts = vec![("pc".into(), "PC".into()), ("vps".into(), "Cloud".into())];
        assert_eq!(says(&panel), "Checking access");
        panel.status.insert("pc".into(), Availability::Offline);
        assert_eq!(says(&panel), "Checking access");
        panel.status.insert("vps".into(), Availability::Offline);
        assert_eq!(says(&panel), "Offline");
        panel.status.insert("vps".into(), Availability::Denied);
        assert_eq!(says(&panel), "Access needed");
        panel.status.insert("pc".into(), Availability::NoConnection);
        assert_eq!(says(&panel), "Choose a computer");
    }

    #[test]
    fn only_the_chosen_computer_can_make_geni_unavailable() {
        let computers = [
            ("pc".to_owned(), "PC".to_owned()),
            ("vps".to_owned(), "Cloud".to_owned()),
        ];
        let none = || serde_json::from_value(serde_json::json!({"tasks": []})).unwrap();
        let mut agents = Agents::default();
        agents.configure(&computers, &computers, true);
        for (host, _) in &computers {
            agents.receive(host, &none());
        }
        let mut panel = Panel {
            hosts: computers.to_vec(),
            ..Default::default()
        };
        agents.unavailable("vps");
        // Nobody chose a computer yet, and the other one answers.
        assert_eq!(panel.away(&agents), None);
        panel.chosen = Some("pc".into());
        assert_eq!(panel.away(&agents), None);
        panel.chosen = Some("vps".into());
        assert_eq!(panel.away(&agents), Some("Cloud"));
        agents.receive("vps", &none());
        assert_eq!(panel.away(&agents), None);
        panel.status.insert("vps".into(), Availability::Denied);
        assert_eq!(panel.away(&agents), Some("Cloud"));
    }

    #[test]
    fn another_computer_waits_until_an_unsent_question_is_let_go() {
        let hosts = vec![("pc".into(), "PC".into()), ("vps".into(), "Cloud".into())];
        let mut panel = Panel {
            open: true,
            verified: true,
            chosen: Some("pc".into()),
            hosts,
            pending_review: Some(togle_session::AttentionId {
                session: 7,
                request: 1,
            }),
            ..Default::default()
        };
        panel.draft.text = "private".into();
        panel.switch_to(1);
        assert_eq!(panel.switching.as_deref(), Some("vps"));
        // A tap that waited for the old computer is over.
        assert!(panel.pending_review.is_none() && panel.pending_page.is_none());
        assert!(panel.pending_send.is_none() && panel.wanted.is_none());
        panel.decide(Decision::Keep);
        assert!(panel.switching.is_none() && panel.wanted.is_none());
        assert_eq!(panel.draft.text, "private");
        panel.switch_to(1);
        panel.switch_to(0);
        assert!(panel.switching.is_none() && panel.wanted.is_none());
        panel.switch_to(1);
        panel.decide(Decision::Go);
        assert_eq!(panel.wanted.as_deref(), Some("vps"));

        // Nothing to lose, so nothing to ask.
        panel.wanted = None;
        panel.draft.text.clear();
        panel.switch_to(1);
        assert!(panel.switching.is_none());
        assert_eq!(panel.wanted.as_deref(), Some("vps"));
    }
}

//! Review the destination before opening a master terminal. A host or profile
//! switch can't silently direct the draft to another agent.
use super::{super::task_feeds::Edit, Feeds, Navigation, Report};
use eframe::egui::{self, Id};
use togle_native_terminal::{
    pages::{
        choices::option,
        route::warning,
        tree::form::{Choices, Fields, Took},
    },
    ui::{AgentMark, Symbol},
    view::{self, *},
};
use togle_session::task_launch::{Linked, Offer, Start, valid_prompt};

#[derive(Default, Clone)]
pub(super) struct Launch(Option<Draft>);

#[derive(Clone)]
struct Draft {
    seed: String,
    personal: Option<u64>,
    text: String,
    selected: Option<(String, Start)>,
    page: Page,
    return_to: Page,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Choose,
    Review,
    Pending,
    Unconfirmed,
    Discard,
}
/// What someone pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Press {
    Computer(String, String),
    Start,
    /// Leaves the page, and asks first when the words changed.
    Back,
    Discard,
}

const AGENT: &str = "task-launch-agent";

fn prompt() -> Id {
    Id::new("task-launch-prompt")
}

impl Draft {
    fn new(seed: &str) -> Self {
        Self {
            seed: seed.into(),
            personal: None,
            text: seed.trim().into(),
            selected: None,
            page: Page::Choose,
            return_to: Page::Review,
        }
    }
    fn accepts(&self, offer: &Offer) -> bool {
        self.personal.is_none() || offer.personal
    }
    fn select(&mut self, device: &str, offer: &Offer) {
        let profile = match offer.profiles.as_slice() {
            [one] => one.key.clone(),
            _ => String::new(),
        };
        self.selected = Some((
            device.into(),
            Start {
                grant: offer.grant.clone(),
                personal: self.personal.is_some(),
                profile,
            },
        ));
        self.page = Page::Review;
    }
    fn current<'a>(&self, reports: &[&Report<'a>]) -> Option<(&'a str, &'a Offer)> {
        let (device, start) = self.selected.as_ref()?;
        let report = reports.iter().find(|r| r.device == device)?;
        let offer = report.tasks.task_start.as_ref()?;
        (self.accepts(offer) && offer.grant == start.grant).then_some((report.name, offer))
    }
    fn submit(&mut self, offer: &Offer) -> Option<Navigation> {
        let (device, target) = self.selected.as_ref()?;
        let text = self.text.trim();
        if self.page != Page::Review || !target.current(offer) || !valid_prompt(text) {
            return None;
        }
        self.page = Page::Pending;
        Some(Navigation::Change(
            device.clone(),
            Edit::Start {
                target: target.clone(),
                text: text.to_string(),
            },
        ))
    }
    fn back(&mut self) -> bool {
        match self.page {
            Page::Pending => return false,
            Page::Discard => self.page = self.return_to,
            _ if self.text.trim() == self.seed.trim() => return true,
            _ => {
                self.return_to = self.page;
                self.page = Page::Discard;
            }
        }
        false
    }
    fn words<'a>(&'a mut self, form: Fields) -> El<'a, Press> {
        let hint = "What should this agent do?";
        form.lines(prompt(), "Task instructions", &mut self.text, hint)
    }

    /// The agents of the chosen computer.
    fn agents(&self, offer: &Offer) -> Choices {
        let chosen = self.selected.as_ref().map(|(_, start)| &start.profile);
        let mut keys = offer.profiles.iter().map(|profile| &profile.key);
        let at = keys.position(|key| Some(key) == chosen);
        Choices::new(offer.profiles.iter().map(|profile| &profile.name), at)
    }

    fn dialog<'a>(
        &'a mut self,
        form: Fields,
        reports: &[&Report<'_>],
        feeds: &Feeds,
    ) -> Dialog<'a, Press> {
        let p = form.p;
        let close = |words: &str| vec![btn(p, Look::Plain, words).on(Press::Back)];
        let (title, body, footer) = match self.page {
            Page::Discard => (
                "Discard changes to this task?",
                block().kid(para("Your original text stays in Tasks.")),
                vec![
                    btn(p, Look::Plain, "Keep editing").on(Press::Back),
                    btn(p, Look::Danger, "Discard changes").on(Press::Discard),
                ],
            ),
            Page::Unconfirmed => {
                let lost =
                    "The task wasn't confirmed. Check the agent terminal before trying again.";
                let lost = feeds.error.as_deref().unwrap_or(lost);
                let rows = form.rows().kids([
                    warning(p, lost).m(0.),
                    para("Your instructions will not be sent again."),
                    self.words(form),
                ]);
                ("Check Sessions and Tasks", rows, close("Close"))
            }
            Page::Choose => (
                "Choose a computer",
                self.computers(form, reports),
                close("Cancel"),
            ),
            Page::Pending | Page::Review => {
                let Some((name, offer)) = self.current(reports) else {
                    let gone = "The original computer or permission is unavailable. Your draft stays on this phone.";
                    let rows = form.rows().kids([warning(p, gone).m(0.), self.words(form)]);
                    return Dialog {
                        title: "Start with an agent".to_owned(),
                        width: 478.,
                        body: rows,
                        footer: close("Cancel"),
                        close: Press::Back,
                    };
                };
                let waits = self.page == Page::Pending || feeds.saving();
                let words = self.text.trim();
                let valid = valid_prompt(words);
                let agents = self.agents(offer);
                let mark = agents.at.and_then(|at| offer.profiles.get(at));
                let mark = mark.and_then(|one| AgentMark::reported(&one.agent));
                let ready = agents.at.is_some() && valid && !waits;
                let bills = if self.personal.is_some() {
                    "Only these instructions go to the new agent. Your task stays on this phone. Usage may be billed to this profile."
                } else {
                    "Opens a new agent terminal. The first line names a shared task. Usage may be billed to this profile."
                };
                let wrong = !valid && !words.is_empty();
                let start = if waits { "Starting…" } else { "Start task" };
                let rows = form
                    .rows()
                    .kid(small(p, format!("{name} · {}", offer.folder)))
                    .kid(match agents.options.is_empty() {
                        true => warning(p, "No agent is available on this computer.").m(0.),
                        false => form.agent(AGENT, "Agent", &agents, mark),
                    })
                    .kid(self.words(form))
                    .kid_if(wrong, || {
                        warning(p, "Use a message of up to 4,000 characters without slash commands or control codes.").m(0.)
                    })
                    .kid(small(p, bills));
                let footer = vec![
                    btn(p, Look::Plain, "Cancel")
                        .disabled(waits)
                        .on(Press::Back),
                    btn(p, Look::Primary, start)
                        .disabled(!ready)
                        .on(Press::Start),
                ];
                ("Start with an agent", rows, footer)
            }
        };
        Dialog {
            title: title.to_owned(),
            width: 478.,
            body,
            footer,
            close: Press::Back,
        }
    }

    fn computers<'a>(&self, form: Fields, reports: &[&Report<'_>]) -> El<'a, Press> {
        let p = form.p;
        let rows: Vec<_> = reports
            .iter()
            .filter_map(|report| {
                let offer = report.tasks.task_start.as_ref()?;
                self.accepts(offer).then(|| {
                    let words = format!("{} · {}", report.name, offer.folder);
                    let press = Press::Computer(report.device.to_owned(), offer.grant.clone());
                    option(p, Symbol::Monitor, text(&words))
                        .mb(8.)
                        .label(words)
                        .on(press)
                })
            })
            .collect();
        if !rows.is_empty() {
            return block().kids(rows);
        }
        let mut words = vec![
            "Waiting for a computer that allows new tasks.",
            "On the computer, open Settings → Devices & access. For this phone, turn on Reply in Chat, Allow phone terminal input, Set up agents, Share project tasks and Add tasks with a new agent.",
        ];
        if self.personal.is_some() {
            words.push(
                "Linking a saved task also needs a current version of Togle on the computer.",
            );
        }
        form.rows().kids(words.into_iter().map(para))
    }
}

impl Launch {
    /// Starts an agent that someone chose in another form. When nothing goes
    /// out, the review opens with the words.
    pub(super) fn start(
        &mut self,
        text: &str,
        device: &str,
        offer: &Offer,
        profile: &str,
    ) -> Option<Navigation> {
        let target = Start {
            grant: offer.grant.clone(),
            personal: false,
            profile: profile.into(),
        };
        let draft = self.0.insert(Draft {
            selected: Some((device.into(), target)),
            page: Page::Review,
            ..Draft::new(text)
        });
        draft.submit(offer)
    }
    pub(super) fn open_personal(&mut self, id: u64, title: &str) {
        self.0.get_or_insert_with(|| Draft {
            personal: Some(id),
            ..Draft::new(title)
        });
    }
    pub(super) fn active(&self) -> bool {
        self.0.is_some()
    }
    pub(super) fn received(
        &mut self,
        host: &str,
        linked: Option<Linked>,
        composer: &mut String,
        attach: impl FnOnce(u64, &str) -> bool,
    ) -> Option<bool> {
        let draft = self.0.as_mut()?;
        if draft.page != Page::Pending
            || draft
                .selected
                .as_ref()
                .is_none_or(|(target, _)| target != host)
        {
            return None;
        }
        let confirmed = match (draft.personal, linked) {
            (None, Some(Linked::Shared(_))) => true,
            (Some(id), Some(Linked::Personal)) => attach(id, &draft.seed),
            _ => false,
        };
        if confirmed {
            if draft.personal.is_none() && composer == &draft.seed {
                composer.clear();
            }
            self.0 = None;
        } else {
            draft.page = Page::Unconfirmed;
        }
        Some(confirmed)
    }
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        reports: &[&Report<'_>],
        feeds: &Feeds,
    ) -> Option<Navigation> {
        let draft = self.0.as_mut()?;
        if draft.page == Page::Choose {
            let mut choices = reports
                .iter()
                .filter_map(|r| Some((r.device, r.tasks.task_start.as_ref()?)))
                .filter(|(_, offer)| draft.accepts(offer));
            if let (Some((device, offer)), None) = (choices.next(), choices.next()) {
                draft.select(device, offer);
            }
        }
        if draft.page == Page::Pending && !feeds.saving() {
            draft.page = Page::Unconfirmed;
        }
        let form = Fields::new(ctx);
        let agents = draft.current(reports).map(|(_, offer)| {
            let keys = offer.profiles.iter().map(|profile| profile.key.clone());
            (draft.agents(offer), keys.collect::<Vec<_>>())
        });
        let grant = draft.selected.as_ref();
        let grant = grant.map(|(device, start)| (device.clone(), start.grant.clone()));
        let id = id.with(("phone-task-launch", grant, draft.page));
        let seen = view::dialog(ctx, id, form.narrow, draft.dialog(form, reports, feeds));
        if let Some((agents, keys)) = agents
            && draft.page == Page::Review
            && let Some(Took::One(at)) = agents.pick(seen.answer(AGENT))
            && let (Some(key), Some((_, start))) = (keys.get(at), &mut draft.selected)
        {
            start.profile.clone_from(key);
            ctx.request_repaint();
        }
        let press = seen.actions.into_iter().next()?;
        ctx.request_repaint();
        match press {
            Press::Computer(device, grant) => {
                let mut offers = reports.iter().filter(|report| report.device == device);
                let offer = offers.find_map(|report| report.tasks.task_start.as_ref())?;
                if offer.grant == grant {
                    draft.select(&device, offer);
                }
            }
            Press::Start => {
                let (_, offer) = draft.current(reports)?;
                return draft.submit(offer);
            }
            Press::Back => {
                if draft.back() {
                    self.0 = None;
                }
            }
            Press::Discard => self.0 = None,
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::task_launch::Profile;
    fn offer() -> Offer {
        Offer {
            personal: true,
            grant: "a".repeat(64),
            folder: "Project".into(),
            profiles: vec![Profile {
                key: "b".repeat(64),
                name: "Release".into(),
                agent: String::new(),
            }],
        }
    }
    #[test]
    fn one_review_targets_one_computer_and_one_profile_once() {
        let mut offer = offer();
        let mut editor = Launch::default();
        let mut composer = String::from(" Check builds ");
        editor.0 = Some(Draft::new(&composer));
        let draft = editor.0.as_mut().unwrap();
        draft.select("original", &offer);
        offer.grant = "c".repeat(64);
        assert!(draft.submit(&offer).is_none());
        offer.grant = "a".repeat(64);
        offer.profiles[0].key = "d".repeat(64);
        assert!(draft.submit(&offer).is_none());
        offer.profiles[0].key = "b".repeat(64);
        assert!(
            matches!(draft.submit(&offer),Some(Navigation::Change(id,Edit::Start{target,text})) if id=="original"&&target.current(&offer)&&text=="Check builds")
        );
        assert!(draft.submit(&offer).is_none());
        assert!(!draft.back());
        assert_eq!(
            editor.received(
                "other",
                Some(Linked::Shared(1)),
                &mut composer,
                |_, _| panic!()
            ),
            None
        );
        composer = "Newer draft".into();
        assert_eq!(
            editor.received(
                "original",
                Some(Linked::Shared(1)),
                &mut composer,
                |_, _| panic!()
            ),
            Some(true)
        );
        assert!(!editor.active());
        assert_eq!(composer, "Newer draft");
    }
    #[test]
    fn a_saved_task_requires_phone_link_support_and_preserves_an_unrelated_draft() {
        let mut offer = offer();
        let mut composer = String::from("Saved title");
        let mut editor = Launch::default();
        editor.open_personal(32, &composer);
        editor.open_personal(40, "Another task");
        let draft = editor.0.as_mut().unwrap();
        draft.select("home", &offer);
        draft.text = "New instructions".into();
        offer.personal = false;
        assert!(!draft.accepts(&offer));
        assert!(draft.submit(&offer).is_none());
        offer.personal = true;
        assert!(
            matches!(draft.submit(&offer),Some(Navigation::Change(_,Edit::Start{target,text})) if target.personal && text=="New instructions")
        );
        assert_eq!(
            editor.received(
                "home",
                Some(Linked::Personal),
                &mut composer,
                |id, title| id == 32 && title == "Saved title"
            ),
            Some(true)
        );
        assert!(!editor.active());
        assert_eq!(composer, "Saved title");
        assert_eq!(
            editor.received(
                "home",
                Some(Linked::Personal),
                &mut composer,
                |_, _| panic!()
            ),
            None
        );
    }
    #[test]
    fn a_lost_send_receipt_leaves_the_prompt_for_review_and_never_retries() {
        let offer = offer();
        let mut composer = "Check builds".to_string();
        let mut editor = Launch(Some(Draft::new(&composer)));
        let draft = editor.0.as_mut().unwrap();
        draft.select("primary", &offer);
        draft.text = "Edited".into();
        assert!(draft.submit(&offer).is_some());
        assert_eq!(
            editor.received("primary", None, &mut composer, |_, _| panic!()),
            Some(false)
        );
        let draft = editor.0.as_mut().unwrap();
        assert!(!draft.back());
        assert!(!draft.back());
        assert!(draft.page == Page::Unconfirmed);
        assert!(draft.submit(&offer).is_none());
        assert_eq!(draft.text, "Edited");
        assert_eq!(composer, "Check builds");
    }
}

//! Review the destination before opening a master terminal. A host or profile
//! switch can't silently direct the draft to another agent.
use super::{
    super::task_feeds::Edit,
    Feeds, Navigation, Report,
    form::{button, heading, label, notice},
};
use eframe::egui::{self, Ui};
use togle_native_terminal::ui::{self, page::ButtonStyle};
use togle_session::{
    quote::REPLY_LIMIT,
    task_launch::{Linked, Offer, Start, valid_prompt},
};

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
    Agent,
    Review,
    Pending,
    Unconfirmed,
    Discard,
}
enum Action {
    Stay,
    Cancel,
    Submit(Navigation),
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
            Page::Agent => self.page = Page::Review,
            Page::Discard => self.page = self.return_to,
            _ if self.text.trim() == self.seed.trim() => return true,
            _ => {
                self.return_to = self.page;
                self.page = Page::Discard;
            }
        }
        false
    }
    fn fields(&mut self, ui: &mut Ui) {
        let field = label(ui, "Task instructions");
        ui.add_space(4.);
        ui.add(
            egui::TextEdit::multiline(&mut self.text)
                .id_salt("task-launch-prompt")
                .hint_text("What should this agent do?")
                .margin(egui::Margin::symmetric(9, 7))
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .char_limit(REPLY_LIMIT),
        )
        .labelled_by(field.id);
        ui.add_space(6.);
    }
    fn show(&mut self, ui: &mut Ui, reports: &[&Report<'_>], feeds: &Feeds) -> Action {
        if self.page == Page::Pending {
            if feeds.saving() {
                heading(ui, "Starting agent…");
                ui.spinner();
                return Action::Stay;
            }
            self.page = Page::Unconfirmed;
        }
        if self.page == Page::Discard {
            heading(ui, "Discard changes to this task?");
            ui.label("Your original text stays in Tasks.");
            if button(ui, "Discard changes", ButtonStyle::Primary, true) {
                return Action::Cancel;
            }
            if button(ui, "Keep editing", ButtonStyle::Link, true) {
                self.back();
            }
            return Action::Stay;
        }
        if self.page == Page::Unconfirmed {
            heading(ui, "Check Agents and Tasks");
            notice(
                ui,
                feeds.error.as_deref().unwrap_or(
                    "The task wasn't confirmed. Check the agent terminal before trying again.",
                ),
            );
            ui.label("Your instructions will not be sent again.");
            self.fields(ui);
        } else if self.page == Page::Choose {
            heading(ui, "Choose a computer");
            let mut found = false;
            for report in reports {
                if let Some(offer) = &report.tasks.task_start
                    && self.accepts(offer)
                {
                    found = true;
                    let title = format!("{} · {}", report.name, offer.folder);
                    if ui::sheet_choice(ui, (report.device, &offer.grant), &title, false).clicked()
                    {
                        self.select(report.device, offer);
                        return Action::Stay;
                    }
                }
            }
            if !found {
                ui.label("Waiting for a computer that allows new tasks.");
                ui.weak("In Devices under Settings on the computer, allow Chat, Terminal, agent setup, shared Tasks and new tasks for this phone.");
                if self.personal.is_some() {
                    ui.weak("Linking a saved task also needs a current version of Togle on the computer.");
                }
            }
        } else if let Some((name, offer)) = self.current(reports) {
            if self.page == Page::Agent {
                heading(ui, "Choose an agent");
                let (_, start) = self
                    .selected
                    .as_mut()
                    .expect("current offer requires a selection");
                for profile in &offer.profiles {
                    if ui::sheet_choice(
                        ui,
                        &profile.key,
                        &profile.name,
                        start.profile == profile.key,
                    )
                    .clicked()
                    {
                        start.profile.clone_from(&profile.key);
                        self.page = Page::Review;
                        return Action::Stay;
                    }
                }
            } else {
                heading(ui, "Start with an agent");
                label(ui, &format!("{name} · {}", offer.folder));
                let agent = self
                    .selected
                    .as_ref()
                    .and_then(|(_, start)| offer.profiles.iter().find(|p| p.key == start.profile));
                ui.add_space(6.);
                if button(
                    ui,
                    agent.map_or("Choose an agent", |p| p.name.as_str()),
                    ButtonStyle::Secondary,
                    !offer.profiles.is_empty(),
                ) {
                    self.page = Page::Agent;
                    return Action::Stay;
                }
                if offer.profiles.is_empty() {
                    notice(ui, "No agent is available on this computer.");
                }
                ui.add_space(10.);
                self.fields(ui);
                ui.weak(if self.personal.is_some(){
                    "Only these instructions go to the new agent. Your task stays on this phone. Usage may be billed to this profile."
                }else{
                    "Opens a new agent terminal. The first line names a shared task. Usage may be billed to this profile."
                });
                let valid = valid_prompt(self.text.trim());
                if !valid && !self.text.trim().is_empty() {
                    notice(
                        ui,
                        "Use a message of up to 4,000 characters without slash commands or control codes.",
                    );
                }
                ui.add_space(10.);
                if button(
                    ui,
                    "Start task",
                    ButtonStyle::Primary,
                    agent.is_some() && valid && !feeds.saving(),
                ) && let Some(action) = self.submit(offer)
                {
                    return Action::Submit(action);
                }
            }
        } else {
            heading(ui, "Start with an agent");
            notice(
                ui,
                "The original computer or permission is unavailable. Your draft stays on this phone.",
            );
            self.fields(ui);
        }
        if button(ui, "Cancel", ButtonStyle::Link, true) && self.back() {
            return Action::Cancel;
        }
        Action::Stay
    }
}
impl Launch {
    pub(super) fn open(&mut self, seed: &str) {
        self.0.get_or_insert_with(|| Draft::new(seed));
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
        let before = draft.page;
        let response = ui::touch_sheet(
            ctx,
            id.with((
                "phone-task-launch",
                draft
                    .selected
                    .as_ref()
                    .map(|(device, start)| (device, &start.grant)),
                before,
            )),
            |ui| draft.show(ui, reports, feeds),
        );
        if draft.page != before {
            ctx.request_repaint();
        }
        if response.should_close() && draft.page == before && draft.back() {
            self.0 = None;
            return None;
        }
        match response.inner {
            Action::Submit(nav) => return Some(nav),
            Action::Cancel => self.0 = None,
            Action::Stay => {}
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
            }],
        }
    }
    #[test]
    fn one_review_targets_one_computer_and_one_profile_once() {
        let mut offer = offer();
        let mut editor = Launch::default();
        let mut composer = String::from(" Check builds ");
        editor.open(&composer);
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
        let mut editor = Launch::default();
        editor.open(&composer);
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

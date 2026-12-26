//! Only an explicit send or review tap can send a request or open a master.
//! The paired desktop answers every submitted question.
use super::super::agents::Agents;
use super::{Command, DeviceGeniScope, Panel, Request, TOUCH, commands::Dialog};
use assistant::OpenPage;
use eframe::egui::Ui;
use togle_native_terminal::ui::assistant::Command as Typed;
use togle_native_terminal::{pages::geni::PHONE_SUGGESTIONS, ui::assistant};
use togle_session::{
    asks::{WorkIntent, work_intent},
    geni_workspace::Target,
    schedules::chat::Others,
};

/// What someone decided when the page asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Keep,
    /// Switches the computer, or clears the conversation.
    Go,
}

pub(super) struct PendingSend {
    schedule: Option<String>,
    host: String,
    scope: DeviceGeniScope,
    text: String,
}

impl Panel {
    /// What goes out: a suggestion or an answer that someone pressed, or else
    /// the draft.
    fn words(&self) -> &str {
        self.asked.as_deref().unwrap_or(&self.draft.text)
    }

    /// One press can wait for a read already on the wire. It belongs only
    /// to this foreground desktop, verified grant, model and exact draft.
    fn send_ready(
        &mut self,
        desktop: &str,
        scope: &DeviceGeniScope,
        pressed: bool,
        working: bool,
    ) -> bool {
        if self.draft.needs_review() {
            self.pending_send = None;
            return false;
        }
        if pressed {
            self.pending_review = None;
            self.pending_send = Some(PendingSend {
                schedule: self.messages.schedule_ticket().map(str::to_owned),
                host: desktop.to_owned(),
                scope: scope.clone(),
                text: self.words().to_owned(),
            });
        }
        if self.pending_send.as_ref().is_some_and(|pending| {
            pending.schedule.as_deref() != self.messages.schedule_ticket()
                || pending.text != self.words()
                || pending.host != desktop
                || pending.scope != *scope
                || self.notice_host() != Some(desktop)
                || self.live_scope.as_ref() != Some(scope)
        }) {
            self.pending_send = None;
            self.asked = None;
        }
        !working && self.pending_send.take().is_some()
    }

    pub(super) fn page_shown(&self, page: OpenPage) -> bool {
        match page {
            OpenPage::Checks => self.checks.shown(),
            // Tasks plans the goals, and answers list the updates.
            OpenPage::Goals => false,
            OpenPage::Work => self.work.shown(),
            OpenPage::Setup => self.setup.shown(),
        }
    }

    pub(super) fn page(
        &mut self,
        ui: &mut Ui,
        page: OpenPage,
        agents: &Agents,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        let host = agents.host(desktop).name;
        match page {
            OpenPage::Setup => {
                let hosts = self.hosts.iter().map(|(id, name)| assistant::setup::Host {
                    id: id.clone(),
                    name: name.clone(),
                    server: agents.is_server(id),
                    scope: scope.grant.clone(),
                });
                self.setup.roster(hosts.collect());
                let query = self.setup.show(ui, TOUCH, desktop, true, !working);
                query.map(Command::Setup)
            }
            OpenPage::Work => self.work_page(ui, host, desktop, scope, working),
            OpenPage::Checks => {
                self.checks.show(ui, TOUCH, host, None);
                self.check_request(desktop, scope, working)
            }
            OpenPage::Goals => None,
        }
    }

    /// The next question after a cleared chat starts a new one on the host.
    fn forget_cleared(&mut self) {
        if self.messages.is_empty() {
            self.previous = None;
        }
    }

    /// This computer still answers for the access that it confirmed.
    pub(super) fn allowed(&self, desktop: &str, scope: &DeviceGeniScope) -> bool {
        self.notice_host() == Some(desktop)
            && self.live_scope.as_ref() == Some(scope)
            && self.skill_scope.as_ref() == Some(scope)
    }

    /// Another computer answers from now on. An unsent question stays with
    /// its own one until someone lets it go.
    pub(super) fn switch_to(&mut self, at: usize) {
        let Some((host, _)) = self.hosts.get(at).cloned() else {
            return;
        };
        self.drop_pending();
        self.clearing = None;
        self.dialog = None;
        if self.chosen.as_ref() == Some(&host) {
            self.switching = None;
        } else if self.needs_discard(&host) {
            self.draft.conceal();
            self.switching = Some(host);
        } else {
            self.switching = None;
            self.wanted = Some(host);
        }
    }

    pub(super) fn decide(&mut self, decision: Decision) {
        if let Some(host) = self.switching.take() {
            self.wanted = (decision == Decision::Go).then_some(host);
            return;
        }
        if let Some(Some(seen)) = self.clearing.take()
            && decision == Decision::Go
            && self.messages.clear_seen(&seen)
        {
            self.error = None;
            self.forget_cleared();
        }
    }

    /// A tap that waited for the connection doesn't follow a change.
    fn drop_pending(&mut self) {
        self.pending_send = None;
        self.pending_page = None;
        self.pending_review = None;
        self.asked = None;
    }

    /// Someone wrote in the box.
    pub(super) fn edited(&mut self) {
        self.error = None;
        self.drop_pending();
        self.skills.edited(&self.draft.text);
    }

    /// The words of the last send went out, or a command took them.
    pub(super) fn wrote(&mut self) {
        if self.asked.take().is_none() {
            self.draft.text.clear();
            self.skills.edited("");
        }
    }

    pub(super) fn current_scope(&self) -> Option<DeviceGeniScope> {
        let scope = self.live_scope.as_ref()?;
        let desktop = self.chosen.as_deref()?;
        self.allowed(desktop, scope).then(|| scope.clone())
    }

    /// A page asked for a connection. Its words wait in the box.
    pub(super) fn suggest(&mut self) {
        if let Some(suggestion) = self.suggestion.take()
            && !self.has_input()
            && assistant::setup::prefill(&mut self.draft, suggestion)
        {
            self.skills.edited(&self.draft.text);
        }
    }

    /// One of the suggestions of an empty chat. Returns whether its words go
    /// out now. A draft in the box stays there.
    pub(super) fn take_suggestion(&mut self, at: usize) -> bool {
        let Some((_, words)) = PHONE_SUGGESTIONS.get(at) else {
            return false;
        };
        if *words == "Plan a goal" {
            self.planning = Some(String::new());
            return false;
        }
        self.asked = Some((*words).to_owned());
        true
    }

    /// What the page needs after it was drawn. A press comes before any read.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow_chat(
        &mut self,
        ui: &Ui,
        agents: &Agents,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
        sent: bool,
        decisions: bool,
    ) -> Option<Command> {
        if self.send_ready(desktop, &scope, sent, working || self.skills.busy()) {
            let mut others = self.hosts.iter().filter(|(id, _)| id != desktop);
            let others = Others {
                any: others.clone().next().is_some(),
                preferred: others.any(|(id, _)| {
                    self.schedule_grant.is_none()
                        || (!agents.is_server(desktop) && agents.is_server(id))
                }),
            };
            let editor = self.draft.editor();
            ui.memory_mut(|memory| memory.surrender_focus(editor));
            ui.ctx().request_repaint();
            let command = self.submit(desktop, scope, others);
            // The next press sends the words in the box.
            self.asked = None;
            return command;
        }
        if self.pending_review.is_some() {
            return self.review_ready(agents, desktop, working);
        }
        if self.stopping != self.ticket {
            self.stopping = None;
        }
        if !working && let Some(ticket) = self.stopping.take() {
            self.error = None;
            let request = Request::Cancel { scope, ticket };
            return Some(Command::Request(desktop.to_owned(), request));
        }
        if let Some(problem) = self.work.take_refused() {
            self.error = Some(problem);
        }
        if let Some(command) = self.skill_request(desktop, scope.clone(), working) {
            return Some(command);
        }
        if let Some(command) = self.todo_request(desktop, &scope, working) {
            return Some(command);
        }
        if decisions && let Some(command) = self.read_waiting(agents, desktop, &scope, working) {
            return Some(command);
        }
        if sent || self.ticket.is_some() {
            return None;
        }
        // A finger on the screen comes before any background read.
        let touched = ui.input(|input| input.pointer.any_down() || input.pointer.any_released());
        if !working
            && !touched
            && let Some(command) = self.messages.take_request()
        {
            let request = Request::History { scope, command };
            return Some(Command::Request(desktop.to_owned(), request));
        }
        if touched && !self.work.pending() || self.pending_send.is_some() {
            return None;
        }
        self.work_request(desktop, scope, working)
    }

    fn check_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working || !self.allowed(desktop, &scope) {
            return None;
        }
        let grant = self.check_grant.clone()?;
        let command = self.checks.take_request()?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Checks {
                scope,
                grant,
                command,
            },
        ))
    }

    fn skill_request(
        &mut self,
        desktop: &str,
        scope: DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working
            || self.live_scope.as_ref() != Some(&scope)
            || self.skill_scope.as_ref() != Some(&scope)
            || self.chosen.as_deref() != Some(desktop)
            || !self.verified
            || !self.open
        {
            return None;
        }
        let command = self.skills.take_request()?;
        Some(Command::Request(
            desktop.to_owned(),
            Request::Skills { scope, command },
        ))
    }

    fn submit(&mut self, desktop: &str, scope: DeviceGeniScope, others: Others) -> Option<Command> {
        if self.ticket.is_some()
            || self.scheduling.is_some()
            || self.draft.needs_review()
            || self.live_scope.as_ref() != Some(&scope)
            || self.notice_host() != Some(desktop)
        {
            return None;
        }
        let words = self.words().to_owned();
        if self.messages.schedule_ticket().is_none()
            && let Some(done) = self.typed(&scope, &words)
        {
            return done;
        }
        let mut prompt = match self.messages.prompt(&words, &self.skills) {
            Ok(prompt) => prompt,
            Err(problem) => {
                self.messages.refresh();
                self.error = Some(problem);
                return None;
            }
        };
        // Geni says in the chat how the to-dos go. No task is open here, so
        // "this task" is a question for the computer.
        let intent = work_intent(&prompt.text).filter(|_| prompt.skill.is_none());
        if let Some(intent) = intent.filter(|intent| *intent != WorkIntent::This) {
            self.error = None;
            self.wrote();
            self.work_through(prompt.text, intent);
            return None;
        }
        // Work with a time is saved in one step, on the computer that it
        // names or else on a server.
        if prompt.skill.is_none()
            && prompt.review.is_none()
            && let Some(Typed::Schedule(words)) = Typed::of(&prompt.text, |_| false)
        {
            self.error = None;
            return Some(Command::Schedule(words));
        }
        prompt.choose_schedule_host = self.choose_schedule_host
            && prompt.skill.is_none()
            && togle_session::schedules::chat::review_hosts(&prompt.text, others);
        prompt.work = self.work.available() && prompt.skill.is_none() && prompt.review.is_none();
        self.error = None;
        self.pending_page = None;
        self.by_hand = self.asked.is_none();
        Some(Command::Request(
            desktop.to_owned(),
            Request::Workspace {
                scope,
                grant: self.schedule_grant.clone(),
                previous: self.previous.clone(),
                prompt,
            },
        ))
    }

    /// The desktop chose a typed destination. Display it only after
    /// checking that it still belongs to the current foreground view.
    pub(super) fn open_requested(&mut self, scope: DeviceGeniScope, target: Target, prompt: &str) {
        if !self.open
            || !self.verified
            || self.live_scope.as_ref() != Some(&scope)
            || !self.draft.is_empty()
        {
            return;
        }
        self.open_target(scope, target, prompt);
    }

    /// `prompt` is what the person typed or the shortcut they chose. A page
    /// opens only when both name the same thing.
    pub(super) fn open_target(&mut self, scope: DeviceGeniScope, target: Target, prompt: &str) {
        match target {
            Target::Page(page) => {
                if page.matches_schedule(prompt) {
                    self.await_page(scope, page);
                } else {
                    self.error = Some("The schedule draft did not match your request.".into());
                }
            }
            Target::Updates(filter) => {
                // The answer stands in the conversation below that page.
                self.work.close();
                let known = assistant::Known::Updates(filter);
                self.messages.known("Show agent updates".into(), known);
            }
            Target::Goal(title) => self.planning = Some(title),
            Target::Checks(interval) => {
                if work_intent(prompt) == Some(WorkIntent::All { personal: false }) {
                    let intent = WorkIntent::All { personal: false };
                    self.work_through(prompt.to_owned(), intent);
                } else if self.check_grant.is_none() {
                    self.error = Some(
                        "Turn on “Allow automatic tasks” for this phone on your computer.".into(),
                    );
                } else {
                    self.checks.open(interval)
                }
            }
            Target::Models if !self.server.models.available() => {
                self.error = Some("Chat models are unavailable on this connection.".into());
            }
            Target::Skills if !self.skills.available() => {
                self.error = Some("Skills are unavailable on this connection.".into());
            }
            // The page shows what this phone can change, and names the
            // computer for the rest.
            Target::Settings | Target::Models | Target::Skills => self.settings = true,
            // The computer that answers manages these.
            Target::Preferences | Target::CreateSkill | Target::Profiles | Target::ServerSetup => {
                self.dialog = Some(Dialog::Managed);
            }
            Target::Service(service) => {
                if togle_session::geni_workspace::commands::service_setup(prompt) == Some(service) {
                    self.setup.open(service, prompt);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;
    use togle_session::checks::CheckCommand;

    fn panel() -> (Panel, DeviceGeniScope) {
        let scope = DeviceGeniScope {
            grant: "g".into(),
            connection: "c".into(),
        };
        (
            Panel {
                open: true,
                verified: true,
                chosen: Some("pc".into()),
                live_scope: Some(scope.clone()),
                skill_scope: Some(scope.clone()),
                draft: {
                    let mut draft = assistant::PromptDraft::default();
                    draft.text = "/activity".into();
                    draft
                },
                ..Panel::default()
            },
            scope,
        )
    }

    #[test]
    fn the_box_stays_above_the_keyboard() {
        for (width, height) in [(320., 205.), (360., 292.), (411., 650.)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let ctx = egui::Context::default();
            togle_native_terminal::theme::apply(&ctx);
            let (mut chat, _) = panel();
            chat.hosts.push(("pc".into(), "Test desktop".into()));
            chat.draft.text.clear();
            let agents = Agents::default();
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    let frame = egui::CentralPanel::default().frame(egui::Frame::NONE);
                    frame.show(ctx, |ui| {
                        let asked = chat.contents(ui, &agents, false, Default::default());
                        assert!(asked.is_none());
                    });
                });
            }
            let editor = ctx.read_response(chat.draft.editor()).unwrap();
            assert!(
                screen.contains_rect(editor.rect),
                "editor {:?} on {screen:?}",
                editor.rect
            );
            assert!(editor.rect.width() > 135.);
        }
    }

    #[test]
    fn a_question_from_another_page_says_why_the_box_did_not_take_it() {
        let (mut chat, _) = panel();
        let words = "What changed today?";
        assert!(!chat.ask(words.into()));
        assert_eq!(chat.draft.text, "/activity");
        let says = |chat: &Panel, why: &str| {
            let error = chat.error.as_deref();
            error.is_some_and(|error| error.contains(why))
        };
        assert!(says(&chat, "has a draft"));
        chat.draft.text.clear();
        chat.ticket = Some("t".into());
        assert!(!chat.ask(words.into()));
        assert!(chat.draft.is_empty() && says(&chat, "still answers"));
        chat.ticket = None;
        assert!(chat.ask(words.into()));
        assert_eq!(chat.draft.text, words);
        assert!(chat.error.is_none());
    }

    #[test]
    fn a_sentence_with_a_time_is_scheduled_by_this_phone() {
        let (mut chat, scope) = panel();
        let words = "Review builds every weekday at 9 AM on Desktop";
        chat.draft.text = words.into();
        let others = Others {
            any: true,
            preferred: false,
        };
        let sent = chat.submit("pc", scope, others);
        assert!(matches!(&sent, Some(Command::Schedule(text)) if text == words));
        // It stays in the composer until a computer has the schedule.
        assert_eq!(chat.draft.text, words);
        chat.scheduled(
            words.into(),
            Err("Schedule access is off on Desktop.".into()),
        );
        assert_eq!(chat.draft.text, words);
        let asked = |chat: &Panel| {
            let last = chat.messages.past().next_back().expect("an answer");
            last.question.to_owned()
        };
        assert_eq!(asked(&chat), "Schedule a task");
        let receipt = assistant::Receipt {
            title: "Review builds".into(),
            line: "Weekdays · 09:00 UTC · Desktop".into(),
            job: None,
        };
        chat.scheduled(words.into(), Ok(receipt));
        assert!(chat.draft.is_empty());
        assert_eq!(asked(&chat), "Schedule “Review builds”");
    }

    #[test]
    fn the_to_dos_start_only_with_the_permission_to_run_them() {
        let (mut chat, scope) = panel();
        let words = "Work through my to-dos";
        let said = |chat: &Panel| {
            let last = chat.messages.past().next_back().expect("an answer");
            last.answer.to_owned()
        };
        chat.open_target(scope.clone(), Target::Checks(None), words);
        assert!(said(&chat).contains("Allow automatic tasks"));
        assert!(chat.todo_request("pc", &scope, false).is_none());

        chat.check_grant = Some("grant".into());
        chat.draft.text = words.into();
        let others = Others {
            any: false,
            preferred: false,
        };
        assert!(chat.submit("pc", scope.clone(), others).is_none());
        assert!(chat.draft.is_empty() && !chat.checks.shown());
        let Some(Command::Request(_, Request::Checks { command, .. })) =
            chat.todo_request("pc", &scope, false)
        else {
            panic!("a request to the computer")
        };
        assert!(matches!(command, CheckCommand::Work { task: None }));
        let run = togle_session::checks::Automatic {
            request: "one".into(),
            last: 4,
            started: 1,
            extra: 0,
            more: true,
            error: None,
            stopped: false,
        };
        assert!(chat.todo_reply(&command, Ok(Some(run))));
        assert_eq!(chat.todos.task(), Some(4));
        let works = ("Check the form", assistant::TodoProgress::Works);
        chat.todo_found(Some(Some(works)));
        assert!(said(&chat).starts_with("I’m working on “Check the form”."));
        chat.stop_todos();
        chat.todos.read_due();
        let next = chat.todo_request("pc", &scope, false);
        assert!(matches!(
            next,
            Some(Command::Request(
                _,
                Request::Checks {
                    command: CheckCommand::StopWork { .. },
                    ..
                }
            ))
        ));
    }

    /// CHK-03: "Stop after this task" ends the run and never goes to a model.
    #[test]
    fn written_words_stop_the_to_dos() {
        let (mut chat, scope) = panel();
        chat.check_grant = Some("grant".into());
        let write = |chat: &mut Panel, words: &str| {
            chat.draft.text = words.into();
            let sent = chat.submit("pc", scope.clone(), Others::default());
            assert!(sent.is_none(), "{words}");
        };
        let ask = |chat: &mut Panel| match chat.todo_request("pc", &scope, false) {
            Some(Command::Request(_, Request::Checks { command, .. })) => Some(command),
            Some(_) => panic!("another request"),
            None => None,
        };
        write(&mut chat, "Stop after this task");
        assert!(ask(&mut chat).is_none(), "Nothing runs.");
        // A start that is still here does not go out.
        write(&mut chat, "Work through my to-dos");
        write(&mut chat, "Stop after this task");
        assert!(ask(&mut chat).is_none());
        // One that is on its way ends as soon as the computer took it.
        write(&mut chat, "Work through my personal tasks");
        let command = ask(&mut chat).expect("a start");
        assert!(matches!(command, CheckCommand::WorkPersonal));
        write(&mut chat, "Stop after this task.");
        let reading = Err("Wait for the latest allowance reading.".into());
        assert!(chat.todo_reply(&command, reading));
        chat.todos.heard = None;
        assert!(ask(&mut chat).is_none(), "It does not ask again.");
        write(&mut chat, "Work through my personal tasks");
        let command = ask(&mut chat).expect("a start");
        write(&mut chat, "Stop after this task.");
        let run = togle_session::checks::Automatic {
            request: "one".into(),
            last: 4,
            started: 1,
            extra: 0,
            more: true,
            error: None,
            stopped: false,
        };
        assert!(chat.todo_reply(&command, Ok(Some(run))));
        let stop = ask(&mut chat).expect("a stop");
        assert!(matches!(stop, CheckCommand::StopWork { request } if request == "one"));
    }

    #[test]
    fn a_cleared_chat_starts_a_new_one_on_the_host() {
        let (mut chat, _) = panel();
        chat.previous = Some("turn".into());
        chat.messages
            .known("What runs next?".into(), assistant::Known::Work);
        chat.forget_cleared();
        assert_eq!(chat.previous.as_deref(), Some("turn"));
        chat.messages.clear();
        chat.forget_cleared();
        assert_eq!(chat.previous, None);
    }

    #[test]
    fn a_refresh_sends_one_question_to_the_selected_desktop_without_local_history() {
        let (mut chat, scope) = panel();
        assert!(!chat.send_ready("pc", &scope, true, true));
        assert!(!chat.send_ready("pc", &scope, false, true));
        assert!(chat.send_ready("pc", &scope, false, false));
        assert!(!chat.send_ready("pc", &scope, false, false));
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        assert_eq!(host, "pc");
        assert!(matches!(&request,Request::Workspace{prompt,..} if prompt.text=="/activity"));
        assert!(chat.messages.is_empty());
        chat.received(
            host,
            request,
            super::super::Reply::Started {
                ticket: "turn".into(),
            },
        );
        assert!(chat.draft.is_empty() && chat.messages.is_empty());
        let collect = || Request::Answer {
            ticket: "turn".into(),
            scope: scope.clone(),
        };
        let answer = || super::super::Reply::Workspace {
            data: togle_session::geni_workspace::Answer {
                text: "/agents".into(),
                control: togle_session::geni_workspace::Control::Answer,
                schedule: None,
            },
        };
        chat.received("other".into(), collect(), answer());
        assert!(chat.messages.is_empty());
        chat.received("pc".into(), collect(), answer());
        assert!(!chat.messages.is_empty());
        assert!(chat.pending_page.is_none());
        chat.draft.text = "Only this question".into();
        let Some(Command::Request(_, Request::Workspace { prompt, .. })) =
            chat.submit("pc", scope, Others::default())
        else {
            panic!()
        };
        assert_eq!(prompt.text, "Only this question");
        assert!(!serde_json::to_string(&prompt).unwrap().contains("agents"));
    }

    #[test]
    fn group_scheduler_requests_the_other_host_only_when_supported() {
        for (capable, other, choose) in [
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            let (mut chat, scope) = panel();
            chat.choose_schedule_host = capable;
            // This phone schedules plain work with a time itself. Words about
            // a brief still go to the computer that runs Geni.
            chat.draft.text = "Review the brief every weekday at 9 AM".into();
            let others = Others {
                any: other,
                preferred: other,
            };
            let Some(Command::Request(host, Request::Workspace { prompt, .. })) =
                chat.submit("pc", scope, others)
            else {
                panic!()
            };
            assert_eq!(host, "pc");
            assert_eq!(prompt.choose_schedule_host, choose);
            assert_eq!(
                serde_json::to_value(&prompt)
                    .unwrap()
                    .get("choose_schedule_host")
                    .is_some(),
                choose
            );
        }
    }
    #[test]
    fn no_provider_response_means_no_answer_or_action() {
        let (mut chat, scope) = panel();
        chat.draft.text = "What is new?".into();
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        assert!(matches!(request, Request::Workspace { .. }));
        chat.received(
            host,
            request,
            super::super::Reply::Started { ticket: "t".into() },
        );
        chat.received(
            "pc".into(),
            Request::Answer {
                scope,
                ticket: "t".into(),
            },
            super::super::Reply::Error {
                message: "Offline".into(),
            },
        );
        assert!(chat.messages.is_empty() && chat.pending_page.is_none());
        assert_eq!(chat.draft.text, "What is new?");
        assert_eq!(chat.error.as_deref(), Some("Offline"));
    }

    /// The computer works on "What is new?" while someone writes the next one.
    fn asks_and_writes() -> (Panel, Request) {
        let (mut chat, scope) = panel();
        chat.draft.text = "What is new?".into();
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        let ticket = "t".to_owned();
        let started = super::super::Reply::Started {
            ticket: ticket.clone(),
        };
        chat.received(host, request, started);
        assert!(chat.draft.is_empty());
        chat.draft.text = "And tomorrow?".into();
        (chat, Request::Answer { scope, ticket })
    }

    const BOTH: &str = "What is new?\n\nAnd tomorrow?";

    #[test]
    fn a_question_without_an_answer_comes_back_before_the_next_words() {
        use super::super::Reply;
        let error = |message: &str| Reply::Error {
            message: message.into(),
        };
        let replies = [
            error("Offline"),
            error(togle_session::geni_history::CHANGED),
            Reply::Canceled,
        ];
        for reply in replies {
            let (mut chat, answer) = asks_and_writes();
            chat.received("pc".into(), answer, reply);
            assert_eq!(chat.draft.text, BOTH);
            assert!(chat.submitted.is_none() && chat.ticket.is_none());
        }
        let breaks: [fn(&mut Panel); 2] = [Panel::failed, Panel::suspend];
        for connection in breaks {
            let (mut chat, _) = asks_and_writes();
            connection(&mut chat);
            connection(&mut chat);
            assert_eq!(chat.draft.text, BOTH);
        }
        // The box has the whole question still, with more behind it.
        let (mut chat, _) = asks_and_writes();
        chat.draft.text = "What is new? And tomorrow?".into();
        chat.failed();
        assert_eq!(chat.draft.text, "What is new? And tomorrow?");
    }

    #[test]
    fn a_question_of_the_last_connection_waits_for_a_review_with_the_next_words() {
        use super::super::Reply;
        let ready = Reply::Ready {
            scope: DeviceGeniScope {
                grant: "g".into(),
                connection: "another".into(),
            },
            skills: false,
            goals: false,
            models: false,
            memory: false,
            team: false,
            history: false,
            assistant: None,
            checks: None,
            scheduling: None,
            choose_schedule_host: false,
            manage: false,
            model: None,
            work: false,
        };
        for reply in [ready, Reply::Unavailable] {
            let (mut chat, _) = asks_and_writes();
            chat.received("pc".into(), Request::Status, reply);
            assert!(chat.draft.text.is_empty() && chat.draft.needs_review());
            chat.draft.reveal();
            chat.draft.restore();
            assert_eq!(chat.draft.text, BOTH);
        }
    }

    #[test]
    fn a_stale_reply_checks_the_current_grant_and_never_retries_the_question() {
        let (mut chat, scope) = panel();
        chat.hosts.push(("pc".into(), "Test desktop".into()));
        let Some(Command::Request(host, request)) =
            chat.submit("pc", scope.clone(), Others::default())
        else {
            panic!()
        };
        chat.received(
            host,
            request,
            super::super::Reply::Started { ticket: "t".into() },
        );
        chat.received(
            "pc".into(),
            Request::Answer {
                scope,
                ticket: "t".into(),
            },
            super::super::Reply::Unavailable,
        );
        assert!(chat.draft.text.is_empty() && chat.draft.needs_review() && !chat.draft.is_empty());
        assert!(chat.submitted.is_none() && chat.ticket.is_none() && chat.previous.is_none());
        assert!(matches!(chat.next(),Some(Command::Request(host,Request::Status)) if host=="pc"));
        chat.received(
            "pc".into(),
            Request::Status,
            super::super::Reply::Unavailable,
        );
        assert!(chat.next().is_none());
        chat.last_check = Some(std::time::Instant::now() - std::time::Duration::from_secs(16));
        assert!(matches!(
            chat.next(),
            Some(Command::Request(_, Request::Status))
        ));
        assert!(chat.draft.text.is_empty() && chat.draft.needs_review() && !chat.draft.is_empty());
    }

    #[test]
    fn an_interrupted_send_never_follows_an_edit_host_grant_or_foreground_change() {
        let changes: [fn(&mut Panel); 6] = [
            |panel| panel.draft.text.push('!'),
            |panel| panel.chosen = Some("different".into()),
            |panel| panel.live_scope.as_mut().unwrap().grant.push('1'),
            |panel| panel.live_scope.as_mut().unwrap().connection.push('1'),
            |panel| panel.close(),
            |panel| panel.suspend(),
        ];
        for change in changes {
            let (mut chat, scope) = panel();
            assert!(!chat.send_ready("pc", &scope, true, true));
            change(&mut chat);
            assert!(!chat.send_ready("pc", &scope, false, false));
            assert!(chat.pending_send.is_none());
            assert!(chat.submitted.is_none());
        }
    }
}
